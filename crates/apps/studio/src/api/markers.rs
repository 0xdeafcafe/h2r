//! `markers.*` (docs/formats/game-markers/gametype-markers.md, "Agent API"): the game type
//! markers of the open map as the viewport draws them (`markers.list`),
//! and the shapes themselves rendered on a grid with no map
//! (`markers.render`), the content render of the marker set.

use std::path::PathBuf;

use scenario_edit::BlockKind;
use scenario_edit::gameplay_view::{self, AreaDress, Batches, State};
use scenario_edit::geometry::{Camera, Gameplay, Tri};
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::marker_view::game_markers::{
    self, Area, AreaState, Form, Kind, Marker, Mesh, Palette, Part, Place, Shape, SpawnUse, Style, Tint,
    boundary::TELEPORTER_SHADER,
};
use scenario_edit::marker_view::{self, GoalRole, Placed};
use scenario_edit::render::{self, Viewport};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::view::Gpu;
use super::{MethodDef, P, Provider, Reply, err};
use crate::App;
use crate::viewport::placements::read_hill_look;

/// The floor of a `markers.render` sheet on a bright background.
const BRIGHT_FLOOR: [f32; 3] = [0.92, 0.92, 0.90];

/// The `markers.*` provider: a GPU for the renders.
#[derive(Default)]
pub struct Markers {
    gpu: Option<Result<Gpu, String>>,
}

const METHODS: &[MethodDef] = &[
    MethodDef {
        name: m::MARKERS_LIST,
        summary: "Every game type marker of the open map as it appears at rest in the level view (`icon` names the detailed plate's drawing, `use` is a spawn's respawn or start): spawns, bomb, flag, ball, teleporter and territory flags, hills (three or more corner flags of one hill are one marker with the area of their hull), race checkpoints, item spawners, the scenario's respawn and initial spawn zones, and trigger volumes. `area_from` says where an area came from: corners (a hill's flags), flags (the flags that size a goal), rules (a race checkpoint), scenario (a spawn zone), default, or null for one the document stores. `material` is what the level view draws the area's boundary with as in the game: the map's `shader` (null when it holds none, and a plain glow stands in), `source` game when Halo 2 draws this marker so itself and nearest when it is a stand-in, the strip's `height` and `colour` (the game's own where `source` is game) and a `note` in words, which also names a goal flag no flag or bomb rule uses. `kind` (a name from markers.render's kinds, e.g. spawn, hill, trigger_volume) and `layer` (spawn_points, flags, netgame_items, trigger_volumes, kill_volumes, bsp_switches) narrow it. A flag of a type the game does not read has no marker",
        params: r#"{"kind?":"string","layer?":"string"}"#,
        result: r#"{"markers":"[{id,kind,layer,team,icon,use,position,facing,label,number,area,area_from,material:{shader,source,height,colour,note},members,bounds,lines,triangles}]","counts":"{kind: integer}"}"#,
        example: r#"{"kind":"spawn"}"#,
        planned: None,
    },
    MethodDef {
        name: m::MARKERS_RENDER,
        summary: "Draw the marker shapes offscreen with the viewport's renderer to a PNG, on a floor grid at the scale of a 0.7 figure (default: the cache directory's studio/markers/; never into a Git checkout). With no `kind`, the contact sheet of every kind in red, blue and neutral (a kind with one fixed colour once); `team` (0 to 7) draws one team; `teams: \"all\"` draws every team and neutral. The edit form carries the team pips (team n draws n + 1). `background` (dark, the default, or bright) is the floor, to check a marker reads on both. `form` (edit or play) draws that form alone; with none, the sheet has a block of rows a form, edit then play (a kind with no play form is an empty cell). `use` (respawn or start) keeps one use of a spawn. Plates turn about the upright to the camera and grow with its distance. `area` ({radius, below?, above?}, {box: {half: [x,y]}, below?, above?}, {sphere: radius} or {path: [[x,y],...], below?, above?}, numbers) replaces the area of a flag return, bomb goal, hill, territory, site, siege goal, race checkpoint or spawn zone. `view`: angled (default), top or front, with +x to the right. `areas` (in_game or simple) draws the kinds that cover ground as the level view draws them instead of in their forms: in_game with the hill shader of the open map (`material` names it, or says why there is none and an upright glow stands in), simple as plain outlines; a block of rows a `state` (rest, hover and selected with none; filtered and active too). Needs no map and no disc, but for that shader",
        params: r#"{"kind?":"string","team?":"integer (0 to 7)","form?":"edit|play","areas?":"in_game|simple","state?":"rest|filtered|active|hover|selected","use?":"respawn|start","area?":"object","view?":"angled|top|front","teams?":"all","background?":"dark|bright","size?":"[w,h] (default [1280,720])","out?":"string"}"#,
        result: r#"{"path":"string","width":"integer","height":"integer","view":"string","background":"dark|bright","forms":"[string]","areas":"in_game|simple|null","states":"[string]","material":"{shader,why}|null","covered":"integer (pixels off the floor's background)","kinds":"[{kind,team,form,state,icon,cell:[col,row],center:[x,y] (pixels),lines,triangles,bounds,pixels (pixels in its projected box the marker changed)}]"}"#,
        example: r#"{"kind":"spawn","form":"edit","out":"$OUT/markers.png","size":[64,48]}"#,
        planned: None,
    },
    MethodDef {
        name: m::MARKERS_AREA_SET,
        summary: "Set or clear the area of a netgame flag (a hill, territory or site flag): one undo step. `id` is the flag as markers.list names it (netgame_flags[3]); `area` is {radius, below?, above?}, {box: {half: [x,y]}, below?, above?} (half lengths along the flag's own axes), {sphere: radius} (no below or above) or {path: [[x,y],...], below?, above?} in plain numbers (a path's points are offsets from the flag), or null to clear. Answers the area as stored (floats in hex, as the document writes it) or null. Refused with Area::validate's sentence, and for a flag that is a corner of a hill with corners",
        params: r#"{"id":"string","area":"object|null"}"#,
        result: r#"{"id":"string","area":"object|null"}"#,
        example: r#"{"id":"netgame_flags[0]","area":{"radius":4}}"#,
        planned: None,
    },
    MethodDef {
        name: m::MARKERS_AREA_CONVERT,
        summary: "Convert a retail hill's corner flags (three or more of one hill type and identifier) to one flag at the hull's centre with that hull as its path area, in one undo step. `id` is any corner. Answers the converted flag and its area",
        params: r#"{"id":"string"}"#,
        result: r#"{"id":"string","area":"object","position":"[x,y,z]"}"#,
        example: r#"{"id":"netgame_flags[0]"}"#,
        planned: None,
    },
];

impl Provider for Markers {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::MARKERS_LIST => Some(list(app, &p)),
            m::MARKERS_RENDER => Some(self.render(app, &p)),
            m::MARKERS_AREA_SET => Some(area_set(app, &p)),
            m::MARKERS_AREA_CONVERT => Some(area_convert(app, &p)),
            _ => None,
        }
    }
}

/// An area as the document writes it: floats as their bits in hex.
fn area_json(a: &Area) -> Value {
    let hex = |f: f32| format!("{:08x}", f.to_bits());
    match &a.shape {
        Shape::Radius(r) => json!({"radius": {
            "radius": hex(*r), "below": hex(a.below), "above": hex(a.above)}}),
        Shape::Box { half } => json!({"box": {
            "half": [hex(half[0]), hex(half[1])], "below": hex(a.below), "above": hex(a.above)}}),
        Shape::Sphere(r) => json!({"sphere": {"radius": hex(*r)}}),
        Shape::Path(points) => json!({"path": {
            "points": points.iter().map(|p| [hex(p[0]), hex(p[1])]).collect::<Vec<_>>(),
            "below": hex(a.below), "above": hex(a.above)}}),
    }
}

/// A flag's index from an id as markers.list names it.
fn flag_index(app: &App, id: &str) -> Result<usize, agent_proto::RpcError> {
    let scenario = super::scenario::open(app)?;
    let bad = || {
        err(
            code::INVALID_PARAMS,
            format!("id: a netgame flag as markers.list names it (netgame_flags[3]), not {id:?}"),
        )
    };
    let n = id
        .strip_prefix("netgame_flags[")
        .and_then(|r| r.strip_suffix(']'))
        .and_then(|n| n.parse::<usize>().ok())
        .ok_or_else(bad)?;
    if n >= scenario.block(scenario_edit::BlockKind::NetgameFlags).len() {
        return Err(err(
            code::INVALID_PARAMS,
            format!("id: the map has no {id}"),
        ));
    }
    Ok(n)
}

fn refused(e: scenario_edit::Error) -> agent_proto::RpcError {
    match e {
        scenario_edit::Error::Declined(why) => err(code::REFUSED, why),
        other => err(code::FAILED, other.to_string()),
    }
}

/// `markers.area.set`.
fn area_set(app: &mut App, p: &P) -> Reply {
    let id = p.str("id")?;
    let index = flag_index(app, id)?;
    // `null` clears; a missing `area` is an error, not a clear.
    let area = match p.0.get("area") {
        None => return Err(err(code::INVALID_PARAMS, "area is required (an object, or null to clear)")),
        Some(Value::Null) => None,
        Some(v) => Some(area_param(v)?),
    };
    app.session.set_area(index, area, None).map_err(refused)?;
    Ok(json!({
        "id": id,
        "area": app.session.flag_area(index).map(area_json),
    }))
}

/// `markers.area.convert`.
fn area_convert(app: &mut App, p: &P) -> Reply {
    let index = flag_index(app, p.str("id")?)?;
    let kept = app.session.convert_hill(index).map_err(refused)?;
    let position = app
        .session
        .markers()
        .iter()
        .find(|m| m.block == scenario_edit::BlockKind::NetgameFlags && m.index == kept)
        .map(|m| m.position);
    Ok(json!({
        "id": format!("netgame_flags[{kept}]"),
        "area": app.session.flag_area(kept).map(area_json),
        "position": position,
    }))
}

fn bounds_json(b: Option<([f32; 3], [f32; 3])>) -> Value {
    match b {
        Some((min, max)) => json!({"min": min, "max": max}),
        None => Value::Null,
    }
}

fn list(app: &App, p: &P) -> Reply {
    let scenario = super::scenario::open(app)?;
    let kind = p.opt_str("kind")?;
    if let Some(k) = kind
        && !Kind::samples().iter().any(|s| s.name() == k)
    {
        return Err(unknown_kind(k));
    }
    let layer = p.opt_str("layer")?;
    if let Some(l) = layer
        && !marker_view::layers().any(|id| id.id() == l)
    {
        let names: Vec<_> = marker_view::layers().map(LayerId::id).collect();
        return Err(err(
            code::INVALID_PARAMS,
            format!("layer: one of {}, not {l:?}", names.join(", ")),
        ));
    }
    let placed = placed_now(app, scenario);
    // The map's team colours, as the viewport draws them (GO2).
    let palette = crate::viewport::gameplay::map_palette(&app.tags);
    let shader = crate::viewport::gameplay::hill_shader(&app.tags);
    let plasma = app.tags.tags().iter().any(|t| t.name == TELEPORTER_SHADER);
    let mut counts = serde_json::Map::new();
    let rows: Vec<Value> = placed
        .iter()
        .filter(|x| kind.is_none_or(|k| x.marker.kind.name() == k))
        .filter(|x| layer.is_none_or(|l| x.layer.id() == l))
        .map(|x| {
            let mesh = x.rest_mesh(&palette);
            let n = counts.entry(x.marker.kind.name().to_owned()).or_insert(json!(0));
            *n = json!(n.as_u64().unwrap_or(0) + 1);
            let mut r = row(x, &mesh);
            r["colour"] = json!(x.rest_colour(&palette));
            let zone = x.zone.and_then(|i| scenario.spawn_zones().zones.get(i));
            r["material"] = material(x, &palette, shader, plasma, zone.is_some_and(|z| z.globals_height));
            r
        })
        .collect();
    Ok(json!({"markers": rows, "counts": counts}))
}

/// Every marker of the open map as the viewport draws it: the document's
/// areas and the scenario's spawn zones included.
pub(crate) fn placed_now(app: &App, scenario: &scenario_edit::Scenario) -> Vec<Placed> {
    let session = &app.session;
    let mut placed = marker_view::placed_with(
        session.markers(),
        |m| Gameplay::of(Some(scenario), m),
        |m| {
            scenario
                .object_tag(m.block, m.index)
                .map_or(game_markers::Item::Equipment, |r| {
                    marker_view::item_of_group(r.group.0)
                })
        },
        |m| session.has_placement_model(m),
        session.volumes(),
        |m| session.marker_area(m),
    );
    placed.extend(marker_view::placed_zones(&scenario.spawn_zones().zones));
    placed
}

/// What a marker's area is drawn with as in the game (`markers.list`'s
/// `material`): the map's shader, or null when it holds none, whether Halo 2
/// draws this marker that way itself, the strip's colour, and what an author
/// should know in words. Null for a marker with no boundary.
fn material(x: &Placed, palette: &Palette, shader: Option<&str>, plasma: bool, globals_height: bool) -> Value {
    let Some(b) = x.boundary() else { return Value::Null };
    let mut note = b.note.to_owned();
    if matches!(x.marker.kind, Kind::TeleporterSender | Kind::TeleporterReceiver) {
        note += if plasma {
            " The map holds teleporter_plasma, whose several textures the strip cannot bind."
        } else {
            " The map holds no teleporter_plasma."
        };
    }
    if x.goal == GoalRole::Unused {
        note += " No flag or bomb rule uses this flag, so the game never makes its ring.";
    }
    if globals_height {
        note += " Its height is the multiplayer globals', drawn here at a zone's default.";
    }
    if shader.is_none() {
        note += " The map holds no hill shader, so a plain glow stands in the strip's place.";
    }
    json!({
        "shader": shader,
        "source": b.source.name(),
        "height": b.height,
        "colour": b.paint(x.rest_colour(palette)),
        "note": note,
    })
}

fn row(x: &Placed, mesh: &Mesh) -> Value {
    json!({
        "id": x.id,
        "kind": x.marker.kind.name(),
        "layer": x.layer.id(),
        "team": x.marker.team,
        "icon": x.marker.kind.icon().map(game_markers::Icon::name),
        "use": spawn_use(&x.marker.kind).map(SpawnUse::name),
        "position": x.place.at,
        "facing": x.place.forward,
        "label": x.label,
        "number": x.number,
        "area": x.marker.kind.area().map(area_json),
        "area_from": x.area_from,
        "members": x.members.iter()
            .map(|(b, i)| format!("{}[{i}]", marker_view::block_name(*b)))
            .collect::<Vec<_>>(),
        "bounds": bounds_json(mesh.bounds()),
        "lines": mesh.lines.len(),
        "triangles": mesh.tris.len(),
    })
}

/// The use of a spawn kind.
fn spawn_use(kind: &Kind) -> Option<SpawnUse> {
    match kind {
        Kind::Spawn(u) => Some(*u),
        _ => None,
    }
}

/// The kind's mesh in `form` with its plate facing the marker's front:
/// the sheet's layout, before plates turn to the camera.
fn front(marker: &Marker, form: Form, palette: &Palette) -> Mesh {
    if form == Form::Edit {
        return marker.mesh(palette);
    }
    let mut mesh = marker.mesh_in(form, palette);
    if marker.kind.parts(form).has(Part::Plate)
        && let (Some(at), Some(plate)) = (marker.kind.plate_at(), marker.icon(palette, None))
    {
        mesh.extend(plate.placed(&Place::facing(at, 0.0)));
    }
    mesh
}

/// How a block of a sheet's rows draws its markers.
#[derive(Clone, Copy)]
enum Look {
    /// The marker's detailed form.
    Form(Form),
    /// Its boundary, as the level view draws it in this state.
    Area(State),
}

impl Look {
    fn form(self) -> Option<Form> {
        match self {
            Look::Form(f) => Some(f),
            Look::Area(_) => None,
        }
    }

    fn state(self) -> Option<&'static str> {
        match self {
            Look::Form(_) => None,
            Look::Area(s) => STATES.iter().find(|(state, _)| *state == s).map(|(_, name)| *name),
        }
    }
}

/// The states of the level view, by the name `state` takes.
const STATES: [(State, &str); 5] = [
    (State::Rest, "rest"),
    (State::Filtered, "filtered"),
    (State::Active, "active"),
    (State::Hover, "hover"),
    (State::Selected, "selected"),
];

/// One cell of a sheet, as drawn.
struct Cell<'a> {
    kind: &'a Kind,
    team: Option<u8>,
    look: Look,
    at: [usize; 2],
    centre: [f32; 3],
    bounds: Option<([f32; 3], [f32; 3])>,
    lines: usize,
    triangles: usize,
}

/// What the level view draws for a marker of `kind` at `place`, seen from
/// `eye`, in `state`.
fn level_look(
    kind: &Kind,
    team: Option<u8>,
    place: Place,
    palette: &Palette,
    dress: AreaDress,
    eye: [f32; 3],
    state: State,
) -> Batches {
    let placed = Placed {
        id: String::new(),
        layer: LayerId::Flags,
        marker: Marker::new(kind.clone(), team),
        modelled_item: false,
        place,
        members: vec![(BlockKind::NetgameFlags, 0)],
        volume: None,
        zone: None,
        goal: GoalRole::Own,
        area_from: None,
        label: None,
        number: None,
        corners: Vec::new(),
    };
    let annotations = gameplay_view::index(vec![placed], &[], &Layers::default());
    gameplay_view::pack_dressed(&annotations, palette, dress, Some(eye), |_| state)
}

/// The box round everything in `batches`.
fn batches_bounds(batches: &Batches) -> Option<([f32; 3], [f32; 3])> {
    let faces = batches.fills.iter().chain(&batches.glyphs).map(|v| v.position);
    let ends = batches.wires.iter().flat_map(|w| [w.a, w.b]).map(|[x, y, z, _]| [x, y, z]);
    let mut points = faces.chain(ends).chain(batches.hill.iter().map(|v| v.position));
    let first = points.next()?;
    Some(points.fold((first, first), |(lo, hi), p| {
        (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k])))
    }))
}

fn unknown_kind(k: &str) -> agent_proto::RpcError {
    let mut names: Vec<&str> = Kind::samples().iter().map(Kind::name).collect();
    names.dedup();
    err(
        code::INVALID_PARAMS,
        format!("kind: one of {}, not {k:?}", names.join(", ")),
    )
}

fn size(p: &P) -> Result<[u32; 2], agent_proto::RpcError> {
    let Some(v) = p.get("size") else {
        return Ok([1280, 720]);
    };
    let a: Option<Vec<u32>> = v.as_array().map(|a| {
        a.iter()
            .filter_map(|x| x.as_u64().and_then(|n| u32::try_from(n).ok()))
            .collect()
    });
    match a.as_deref() {
        Some(&[w, h]) if (1..=8192).contains(&w) && (1..=8192).contains(&h) => Ok([w, h]),
        _ => Err(err(
            code::INVALID_PARAMS,
            format!("size: [w, h] of 1..8192, not {v}"),
        )),
    }
}

/// `area` of `markers.render` and `markers.area.set`: a radius, a box, a
/// sphere or a path, in plain numbers.
fn area_param(v: &Value) -> Result<Area, agent_proto::RpcError> {
    let bad = |why: &str| err(code::INVALID_PARAMS, format!("area: {why}, not {v}"));
    let num = |k: &str, default: f32| match v.get(k) {
        None => Ok(default),
        Some(x) => x
            .as_f64()
            .map(|f| f as f32)
            .ok_or_else(|| bad(&format!("{k} a number"))),
    };
    let float = |x: &Value, what: &str| {
        x.as_f64()
            .map(|f| f as f32)
            .ok_or_else(|| bad(&format!("{what} a number")))
    };
    let shapes = ["radius", "box", "sphere", "path"].map(|k| v.get(k));
    if shapes.iter().flatten().count() != 1 {
        return Err(bad("{radius}, {box}, {sphere} or {path} (one of them)"));
    }
    let sphere = shapes[2].is_some();
    if sphere && (v.get("below").is_some() || v.get("above").is_some()) {
        return Err(bad("a sphere has no below or above"));
    }
    let (below, above) = (num("below", Area::default().below)?, num("above", Area::default().above)?);
    let mut area = match shapes {
        [Some(r), None, None, None] => Area::radius(float(r, "radius")?),
        [None, Some(b), None, None] => {
            let half: Option<Vec<f32>> = b.get("half").and_then(Value::as_array).and_then(|h| {
                h.iter().map(|x| x.as_f64().map(|f| f as f32)).collect()
            });
            match half.as_deref() {
                Some(&[x, y]) => Area::boxed([x, y]),
                _ => return Err(bad("box {half: [x, y]}")),
            }
        }
        [None, None, Some(r), None] => Area::sphere(float(r, "sphere")?),
        [None, None, None, Some(points)] => {
            let points: Option<Vec<[f32; 2]>> = points.as_array().and_then(|a| {
                a.iter()
                    .map(|p| {
                        let p = p.as_array().filter(|p| p.len() == 2)?;
                        Some([p[0].as_f64()? as f32, p[1].as_f64()? as f32])
                    })
                    .collect()
            });
            Area::path(points.ok_or_else(|| bad("path a list of [x, y]"))?)
        }
        _ => return Err(bad("{radius}, {box}, {sphere} or {path} (one of them)")),
    };
    if !sphere {
        area.below = below;
        area.above = above;
    }
    area.validate()
        .map_err(|e| err(code::INVALID_PARAMS, format!("area: {e}")))?;
    Ok(area)
}

impl Markers {
    fn render(&mut self, app: &App, p: &P) -> Reply {
        let size = size(p)?;
        let view = p.opt_str("view")?.unwrap_or("angled");
        let (yaw, pitch) = match view {
            "angled" => (-1.9_f32, 0.8_f32),
            "top" => (-std::f32::consts::FRAC_PI_2, 1.5),
            "front" => (-std::f32::consts::FRAC_PI_2, 0.2),
            _ => {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("view: angled, top or front, not {view:?}"),
                ));
            }
        };
        let team = match p.opt_u64("team")? {
            Some(t) if t < 8 => Some(Some(t as u8)),
            Some(t) => {
                return Err(err(code::INVALID_PARAMS, format!("team: 0 to 7, not {t}")));
            }
            None => None,
        };
        // `teams: "all"` draws every team and neutral (GO2's form sheets).
        let all_teams = match p.opt_str("teams")? {
            None => false,
            Some("all") if team.is_none() => true,
            Some("all") => {
                return Err(err(code::INVALID_PARAMS, "teams: give team or teams, not both"));
            }
            Some(t) => return Err(err(code::INVALID_PARAMS, format!("teams: all, not {t:?}"))),
        };
        // The floor: dark (the default) or bright, to check a marker reads
        // on both.
        let bright = match p.opt_str("background")? {
            None | Some("dark") => false,
            Some("bright") => true,
            Some(b) => {
                return Err(err(code::INVALID_PARAMS, format!("background: dark or bright, not {b:?}")));
            }
        };
        let mut kinds = Kind::samples();
        if let Some(k) = p.opt_str("kind")? {
            kinds.retain(|s| s.name() == k);
            if kinds.is_empty() {
                return Err(unknown_kind(k));
            }
        }
        let forms: Vec<Form> = match p.opt_str("form")? {
            None => Form::ALL.to_vec(),
            Some(f) => vec![Form::of_name(f).ok_or_else(|| {
                err(code::INVALID_PARAMS, format!("form: edit or play, not {f:?}"))
            })?],
        };
        // The level view's look of the areas, a block of rows a state, in
        // place of the forms.
        let areas = match p.opt_str("areas")? {
            None if p.opt_str("state")?.is_some() => {
                return Err(err(code::INVALID_PARAMS, "state: give areas (in_game or simple) with it"));
            }
            None => None,
            Some(_) if p.opt_str("form")?.is_some() => {
                return Err(err(code::INVALID_PARAMS, "areas: draws the level view's look, not a form"));
            }
            Some(a) => Some(Style::of_name(a).ok_or_else(|| {
                err(code::INVALID_PARAMS, format!("areas: in_game or simple, not {a:?}"))
            })?),
        };
        let blocks: Vec<Look> = match (areas, p.opt_str("state")?) {
            (None, _) => forms.iter().copied().map(Look::Form).collect(),
            (Some(_), None) => [State::Rest, State::Hover, State::Selected].map(Look::Area).to_vec(),
            (Some(_), Some(s)) => {
                let (state, _) = STATES.iter().find(|(_, name)| *name == s).ok_or_else(|| {
                    err(code::INVALID_PARAMS, format!("state: rest, filtered, active, hover or selected, not {s:?}"))
                })?;
                vec![Look::Area(*state)]
            }
        };
        if areas.is_some() {
            kinds.retain(|k| k.boundary().is_some());
            if kinds.is_empty() {
                return Err(err(code::INVALID_PARAMS, "areas: the kind covers no ground"));
            }
        }
        if let Some(u) = p.opt_str("use")? {
            let using = [SpawnUse::Respawn, SpawnUse::Start]
                .into_iter()
                .find(|s| s.name() == u)
                .ok_or_else(|| {
                    err(code::INVALID_PARAMS, format!("use: respawn or start, not {u:?}"))
                })?;
            if kinds.iter().all(|k| spawn_use(k).is_none()) {
                return Err(err(code::INVALID_PARAMS, "use: only a spawn has a use"));
            }
            kinds.retain(|k| spawn_use(k).is_none_or(|s| s == using));
        }
        if let Some(v) = p.get("area") {
            let area = area_param(v)?;
            if kinds.iter().all(|k| k.area().is_none()) {
                return Err(err(
                    code::INVALID_PARAMS,
                    "area: the kind has no area (flag_return, bomb_goal, hill, territory, siege_site and siege_goal do)",
                ));
            }
            for a in kinds.iter_mut().filter_map(Kind::area_mut) {
                *a = area.clone();
            }
        }
        let out = match p.opt_str("out")? {
            Some(o) => PathBuf::from(o),
            None => {
                let mut stem = match p.opt_str("kind")? {
                    Some(k) => k.to_owned(),
                    None => "sheet".to_owned(),
                };
                if let Some(areas) = areas {
                    stem = format!("{stem}_{}", areas.name());
                }
                if let [only] = blocks[..]
                    && let Some(name) = only.form().map(Form::name).or(only.state())
                {
                    stem = format!("{stem}_{name}");
                }
                studio_proto::output_dir()
                    .join("markers")
                    .join(format!("{stem}_{view}.png"))
            }
        };
        super::docs::outside_git(&out)?;

        // The items: each kind in each team it is drawn in, in each form
        // a block of rows.
        let palette = Palette::default();
        let teams: Vec<Option<u8>> = match team {
            Some(t) => vec![t],
            None if all_teams => (0..8).map(Some).chain([None]).collect(),
            None => vec![Some(0), Some(1), None],
        };
        let mut items: Vec<(Kind, Option<u8>)> = Vec::new();
        for k in kinds {
            // The level view draws an area nobody owns in neutral, whatever
            // its flag's team (`Placed::drawn_team`).
            if areas.is_some() && !k.area_owned() {
                items.push((k, None));
                continue;
            }
            let varies = !matches!(k.tint(), Tint::Fixed(_));
            for &t in &teams {
                if varies || items.last().is_none_or(|(l, _)| *l != k) {
                    items.push((k.clone(), t));
                }
            }
        }
        // The drawing of each, plate to the front, for the cell's size.
        let fronts: Vec<Vec<Mesh>> = blocks
            .iter()
            .map(|&look| {
                items
                    .iter()
                    .map(|(k, t)| match (look, k.boundary()) {
                        (Look::Form(f), _) => front(&Marker::new(k.clone(), *t), f, &palette),
                        (Look::Area(_), Some(b)) => b.edge([1.0; 3], AreaState::Rest),
                        (Look::Area(_), None) => Mesh::default(),
                    })
                    .collect()
            })
            .collect();
        // One cell for all, wide enough for the widest.
        let reach = fronts
            .iter()
            .flatten()
            .flat_map(|m| m.points())
            .fold(0.0_f32, |r, q| r.max(q[0].abs()).max(q[1].abs()));
        let cell = (2.0 * reach + 0.6).max(2.4);
        let aspect = size[0] as f32 / size[1] as f32;
        let cols = ((items.len() as f32 * aspect).sqrt().ceil() as usize)
            .clamp(1, items.len());
        // A form, or a state, takes its own rows.
        let block_rows = items.len().div_ceil(cols);
        let rows = block_rows * blocks.len();
        let at = |col: usize, row: usize| {
            [
                (col as f32 - (cols as f32 - 1.0) / 2.0) * cell,
                ((rows as f32 - 1.0) / 2.0 - row as f32) * cell,
            ]
        };
        let half = [cols as f32 * cell / 2.0, rows as f32 * cell / 2.0];

        let mut cam = Camera {
            target: [0.0, 0.0, 0.3],
            yaw,
            pitch,
            ..Camera::default()
        };
        let tan = (cam.fov_y * 0.5).tan();
        let fit = (half[1] / tan).max(half[0] / (tan * aspect));
        cam.distance = (fit * 1.15 + 1.5).max(3.0);
        // An angled view of a tall sheet (every team) pushes its near
        // rows off the picture: back off until the grid's corners, at the
        // floor and a marker's height, are all inside it.
        let corners: Vec<[f32; 3]> = [-1.0f32, 1.0]
            .into_iter()
            .flat_map(|sx| [-1.0f32, 1.0].map(|sy| (sx, sy)))
            .flat_map(|(sx, sy)| [0.0, 2.0 * reach].map(|z| [sx * half[0], sy * half[1], z]))
            .collect();
        let inside = |c: &Camera| {
            corners.iter().all(|&p| {
                c.project(p, aspect)
                    .is_some_and(|[u, v]| (0.02..=0.98).contains(&u) && (0.02..=0.98).contains(&v))
            })
        };
        for _ in 0..32 {
            if inside(&cam) {
                break;
            }
            cam.distance *= 1.1;
        }
        let eye = cam.eye();

        let gpu = self
            .gpu
            .get_or_insert_with(|| Gpu::new().map_err(|e| format!("{e:#}")));
        let gpu = match gpu {
            Ok(g) => g,
            Err(e) => return Err(err(code::NO_GPU, format!("no renderer here: {e}"))),
        };
        let mut vp = Viewport::new(&gpu.device);
        vp.set_layers(&Layers::default());
        // The open map's own material, as the level view reads it.
        let material = match areas {
            Some(Style::InGame) => Some(match read_hill_look(&*app) {
                Ok((look, name)) => {
                    vp.set_hill_look(&gpu.device, &gpu.queue, Some(std::sync::Arc::new(look)));
                    json!({"shader": name, "why": null})
                }
                Err(e) => json!({"shader": null, "why": e}),
            }),
            _ => None,
        };
        let dress = AreaDress { style: areas.unwrap_or_default(), strips: vp.has_hill_look() };

        let mut level = Batches::default();
        let (mut faces, mut lines) = (Vec::new(), Vec::new());
        let mut shown = Vec::new();
        for (f, &look) in blocks.iter().enumerate() {
            for (i, ((kind, t), front)) in items.iter().zip(&fronts[f]).enumerate() {
                let (col, row) = (i % cols, f * block_rows + i / cols);
                let [x, y] = at(col, row);
                // A volume stands on the floor, whatever its solid.
                let lift = match kind {
                    Kind::Volume(..) => -front.bounds().map_or(0.0, |b| b.0[2]),
                    _ => 0.0,
                };
                let as_cell = |bounds, lines, triangles| Cell {
                    kind,
                    team: *t,
                    look,
                    at: [col, row],
                    centre: [x, y, 0.35],
                    bounds,
                    lines,
                    triangles,
                };
                let form = match look {
                    Look::Form(form) => form,
                    Look::Area(state) => {
                        let place = Place::facing([x, y, 0.0], 0.0);
                        let drawn = level_look(kind, *t, place, &palette, dress, eye, state);
                        let corners = drawn.fills.len() + drawn.glyphs.len() + drawn.hill.len();
                        shown.push(as_cell(batches_bounds(&drawn), drawn.wires.len(), corners / 3));
                        level.extend(drawn);
                        continue;
                    }
                };
                let marker = Marker::new(kind.clone(), *t);
                // The plate turns about the upright to face the camera
                // and grows with its distance.
                let place = Place::facing([x, y, lift], 0.0);
                let mut placed = marker_view::mesh_turned_always(
                    kind,
                    marker.colour(&palette),
                    None,
                    form,
                    &place,
                    eye,
                );
                // The edit form's team pips (`Marker::pips`).
                if form == Form::Edit {
                    placed.extend(marker.pips(marker.colour(&palette)).placed(&place));
                }
                let (fa, li) = marker_view::vertices(&placed);
                faces.extend(fa);
                lines.extend(li);
                shown.push(as_cell(placed.bounds(), placed.lines.len(), placed.tris.len()));
            }
        }
        // The floor, and its grid a cell apart.
        let floor = [
            [-half[0], -half[1], 0.0],
            [half[0], -half[1], 0.0],
            [half[0], half[1], 0.0],
            [-half[0], half[1], 0.0],
        ];
        let tris = [
            Tri { p: [floor[0], floor[1], floor[2]], n: [0.0, 0.0, 1.0] },
            Tri { p: [floor[0], floor[2], floor[3]], n: [0.0, 0.0, 1.0] },
        ];
        let mut grid = Vec::new();
        let mut rule = |a: [f32; 3], b: [f32; 3]| {
            for position in [a, b] {
                grid.push(render::Vertex {
                    alpha: 1.0,
                    position,
                    center: position,
                    normal: [0.0, 0.0, 1.0],
                    color: if bright { [0.70, 0.72, 0.75] } else { [0.28, 0.30, 0.34] },
                });
            }
        };
        for c in 0..=cols {
            let x = -half[0] + c as f32 * cell;
            rule([x, -half[1], 0.004], [x, half[1], 0.004]);
        }
        for r in 0..=rows {
            let y = -half[1] + r as f32 * cell;
            rule([-half[0], y, 0.004], [half[0], y, 0.004]);
        }

        if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)
                .map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
        }
        if bright {
            let floor: Vec<render::Vertex> = tris
                .iter()
                .flat_map(|t| t.p)
                .map(|position| render::Vertex {
                    alpha: 1.0,
                    position,
                    center: position,
                    normal: [0.0, 0.0, 1.0],
                    color: BRIGHT_FLOOR,
                })
                .collect();
            vp.set_world_vertices(&gpu.device, &floor);
        } else {
            vp.set_world(&gpu.device, &tris);
        }
        vp.set_layer_overlay(&gpu.device, LayerId::Flags, &faces, &lines);
        vp.set_gameplay(&gpu.device, &gpu.queue, &level);
        vp.set_layer_overlay(&gpu.device, LayerId::Markers, &[], &grid);
        vp.render(&gpu.device, &gpu.queue, &cam, size);
        let texture = vp
            .color_texture()
            .ok_or_else(|| err(code::FAILED, "the viewport drew nothing"))?;
        let rgba = crate::headless::read_texture(&gpu.device, &gpu.queue, texture)
            .map_err(|e| err(code::FAILED, format!("{e:#}")))?;
        crate::headless::write_png(&out, &rgba, texture.width(), texture.height())
            .map_err(|e| err(code::FAILED, format!("{e:#}")))?;
        // What is not the clear colour of the corner pixel.
        let corner: [u8; 3] = [rgba[0], rgba[1], rgba[2]];
        let covered = rgba
            .chunks_exact(4)
            .filter(|px| (0..3).any(|k| px[k].abs_diff(corner[k]) > 2))
            .count();
        let (tw, th) = (texture.width(), texture.height());
        // The same view with no markers: what each cell changed.
        vp.set_layer_overlay(&gpu.device, LayerId::Flags, &[], &[]);
        vp.set_gameplay(&gpu.device, &gpu.queue, &Batches::default());
        vp.render(&gpu.device, &gpu.queue, &cam, size);
        let bare_texture = vp
            .color_texture()
            .ok_or_else(|| err(code::FAILED, "the viewport drew nothing"))?;
        let bare = crate::headless::read_texture(&gpu.device, &gpu.queue, bare_texture)
            .map_err(|e| err(code::FAILED, format!("{e:#}")))?;
        let (w, h) = (tw as f32, th as f32);
        // The pixels inside the projected box of `bounds` that the marker
        // changed by more than a step of 8 in a channel.
        let changed = |bounds: Option<([f32; 3], [f32; 3])>| -> usize {
            let Some((lo, hi)) = bounds else { return 0 };
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for i in 0..8usize {
                let p: [f32; 3] = std::array::from_fn(|k| if i & (1 << k) != 0 { hi[k] } else { lo[k] });
                if let Some([u, v]) = cam.project(p, w / h) {
                    (x0, y0) = (x0.min(u * w), y0.min(v * h));
                    (x1, y1) = (x1.max(u * w), y1.max(v * h));
                }
            }
            if x0 > x1 {
                return 0;
            }
            let clamp = |v: f32, n: u32| (v.max(0.0) as u32).min(n);
            let (x0, x1) = (clamp(x0.floor(), tw), clamp(x1.ceil() + 1.0, tw));
            let (y0, y1) = (clamp(y0.floor(), th), clamp(y1.ceil() + 1.0, th));
            let mut n = 0;
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = ((y * tw + x) * 4) as usize;
                    if (0..3).any(|k| rgba[i + k].abs_diff(bare[i + k]) > 8) {
                        n += 1;
                    }
                }
            }
            n
        };
        let kinds: Vec<Value> = shown
            .iter()
            .map(|c| {
                let px = cam
                    .project(c.centre, w / h)
                    .map(|[u, v]| [(u * w).round(), (v * h).round()]);
                json!({
                    "kind": c.kind.name(),
                    "team": c.team,
                    "form": c.look.form().map(Form::name),
                    "state": c.look.state(),
                    "icon": c.kind.icon().map(game_markers::Icon::name),
                    "cell": c.at,
                    "center": px,
                    "lines": c.lines,
                    "triangles": c.triangles,
                    "bounds": bounds_json(c.bounds),
                    "pixels": changed(c.bounds),
                })
            })
            .collect();
        Ok(json!({
            "path": out.display().to_string(),
            "width": tw,
            "height": th,
            "view": view,
            "background": if bright { "bright" } else { "dark" },
            "forms": blocks.iter().filter_map(|b| b.form()).map(Form::name).collect::<Vec<_>>(),
            "areas": areas.map(Style::name),
            "states": blocks.iter().filter_map(|b| b.state()).collect::<Vec<_>>(),
            "material": material,
            "covered": covered,
            "kinds": kinds,
        }))
    }
}
