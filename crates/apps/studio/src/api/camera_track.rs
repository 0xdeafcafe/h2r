//! `camera_track.*`: camera tracks (`trak`) read, edited, seeded, imported
//! from a JMA, checked, assigned to a unit or a vehicle seat, the editor's
//! selection and pitch, and the paired game's preview
//! (docs/apps/studio/camera-tracks.md). The document is
//! `app::assets::camera_track`; the preview is `tune.plan` and
//! `tune.apply` over the paired game's loaded track.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::import::copy_error;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::assets::camera_track::{self as track, Anchor, PointEdit};
use jma::camera_track::{self as ct, ImportOptions, Point};

const TRACK: &str = "string: item:<package>:<n>, trak:<path> or a path (default the open track)";

const METHODS: &[MethodDef] = &[
    def(
        m::CAMERA_TRACK_READ,
        "A camera track's control points: each offset from the camera marker (forward, left, up), orientation (i, j, k, w) and pitch in degrees, with its check. A track is a package's tag item (editable), else the open map's, else the tag repository's (read only). editor is the camera track editor's state: the open track, the selected point, the scrubbed pitch, the placement it rides on in World and the game track live preview follows",
        r#"{"track?":"string (default the open track)"}"#,
        r#"{"track":"string","origin":"{kind:package|map|repository,package?,item?,source?,asset?}","editable":"boolean","flags":"integer","points":"[{index,position,orientation,pitch}]","check":"{ok,findings:[{severity,code,point,why}]}","editor":"{open,selected,pitch,anchor,live,undo,redo,said}"}"#,
        r#"{"track":"item:track-test:0"}"#,
    ),
    def(
        m::CAMERA_TRACK_SET,
        "Edit a package camera track, one undo step a call (the editor's): points replaces every point ({position, pitch degrees | orientation}); point changes one point's offset, pitch or orientation; insert adds a point after `after` (or before the first) halfway to its neighbour, refused at 13 points; remove takes one out, refused at 9; swap trades two neighbours' offsets, each keeping its pitch; flip conjugates every orientation (a Halo 1 track's pitch falls); undo and redo step the open track's edits. Answers the track as camera_track.read does. With live preview on, the edit is written onto the paired game's track too",
        r#"{"track?":"string (default the open track)","points?":"[{position,pitch?,orientation?}]","point?":"{index,position?,pitch?,orientation?}","insert?":"{after?}","remove?":"integer","swap?":"integer (with the next)","flip?":"boolean","undo?":"boolean","redo?":"boolean"}"#,
        r#"{"track":"camera_track.read's answer"}"#,
        r#"{"track":"item:track-test:0","point":{"index":1,"position":[-0.6,0.0,2.1]}}"#,
    ),
    def(
        m::CAMERA_TRACK_NEW,
        "A new package camera track at `path`, seeded from `from` (default globals\\default_unit_camera_track) with every orientation conjugated when its pitch falls (the default's does, a copy of Halo 1's), its tab opened. Refused when the path is taken or no package is named and none is the edit target",
        r#"{"path":"string","package?":"string (default the edit target)","from?":"string (a track, as camera_track.read takes)"}"#,
        r#"{"package":"string","tag":"string","source":"string","item":"integer","asset":"string","track":"string","seed":"{from,origin,flipped,points}"}"#,
        r#"{"path":"camera\\new_track","package":"track-test","from":"item:track-test:0"}"#,
    ),
    def(
        m::CAMERA_TRACK_IMPORT,
        "A JMA's camera frames as control points: one a frame in frame order (frames picks and orders them), each the camera node's position (in the marker node's frame when marker names one, else the model's; JMA units over 100) and the pitch of its forward axis, its yaw and roll dropped and listed; frames whose pitch falls are turned round. node defaults to the one node named *camera*, else the only node; conjugate defaults to true before version 16394. Written over the package track `track`, or as a new track at `path`",
        r#"{"file":"string (a .jma)","track?":"string (a package track to write over)","path?":"string (a new track)","package?":"string","node?":"string","marker?":"string","frames?":"[integer]","conjugate?":"boolean"}"#,
        r#"{"asset":"string","track":"string","import":"{file,version,frames,node,marker,reversed,conjugated,dropped:[{frame,degrees}]}"}"#,
        r#"{"file":"$OUT/camera.jma","path":"camera\\imported","package":"track-test"}"#,
    ),
    def(
        m::CAMERA_TRACK_CHECK,
        "What a camera track must hold, and what every retail track holds: two points or more (warning outside 9 to 13), finite values, unit quaternions (error), a pitch that rises point to point (error: the engine's search assumes it), a pitch alone at each point, -90 to +90 degrees end to end, and the camera looking down from above (warnings)",
        r#"{"track?":"string (default the open track)"}"#,
        r#"{"track":"string","ok":"boolean","findings":"[{severity:error|warning,code:count|finite|unit|order|range|pitch_only|looks_down,point,why}]","points":"integer"}"#,
        r#"{"track":"item:track-test:0"}"#,
    ),
    def(
        m::CAMERA_TRACK_ASSIGN,
        "Point a unit's camera track at a track: an edit line in `package` (default the edit target) for `map` (asset.fork's file, edits/<map>.yaml) setting unit.camera_tracks[slot].track of a bipd or vehi, or seats[seat].camera_tracks[slot].track of a vehicle seat. Refused when the track's check finds an error, or when the open map holds the unit and the block has no element `slot` (an edit line sets an element the tag has)",
        r#"{"track":"string","unit":"string (bipd:<path> or vehi:<path>)","seat?":"integer","slot?":"integer (default 0)","map":"string","package?":"string"}"#,
        r#"{"package":"string","tag":"string","map":"string","file":"string","item":"integer","path":"string","value":"string","slots_checked":"boolean","check":"{ok,findings}"}"#,
        r#"{"track":"item:track-test:0","unit":"vehi:objects\\vehicles\\test\\test","seat":0,"map":"example","package":"track-test"}"#,
    ),
    def(
        m::CAMERA_TRACK_SELECT,
        "The camera track editor: open a package track (track), select a point (point; deselect clears it), set the placement it rides on in World (anchor: selection for the selected placement's position and yaw, or {position, yaw}), turn live preview on onto a track the paired game has loaded (live: a trak path) or off (live_off), or close it. The anchor and live preview are the open track's: opening another keeps them for it and gives the other its own (none until set). The window's list, side view and World handles show the same selection",
        r#"{"track?":"string","point?":"integer","deselect?":"boolean","anchor?":"selection|{position,yaw}","live?":"string","live_off?":"boolean","close?":"boolean"}"#,
        r#"{"open":"string|null","selected":"integer|null","pitch":"number","anchor":"{position,yaw}|null","live":"string|null","undo":"integer","redo":"integer","said":"string|null"}"#,
        r#"{"track":"item:track-test:0","point":2,"anchor":{"position":[0.0,0.0,0.0],"yaw":0.0}}"#,
    ),
    def(
        m::CAMERA_TRACK_SCRUB,
        "Put the editor's pitch at `pitch` degrees (held to -90..90) and read the camera there: its offset blended between the two points whose pitch brackets it (the engine samples a spline through them), and, with an anchor, where it stands in World and which way it looks. The window's pitch slider and the World inset show the same",
        r#"{"pitch":"number (degrees, up positive)"}"#,
        r#"{"pitch":"number","offset":"[x,y,z]|null","world":"{position,yaw,pitch}|null"}"#,
        r#"{"pitch":-30.0}"#,
    ),
    def(
        m::CAMERA_TRACK_PREVIEW,
        "Write a track's points onto a camera track the paired game has loaded (onto, default the track's own path), so its third-person camera uses them at once: tune.plan checks the loaded track has as many points (refused otherwise: a block cannot grow or shrink live), then tune.apply sends every point's position and orientation in one edit.batch (tune.drop reverts it). REFUSED without a paired game that takes edits",
        r#"{"track?":"string (default the open track)","onto?":"string (a trak path the game has loaded)"}"#,
        r#"{"track":"string","onto":"string","points":"integer","tune":"tune.apply's answer"}"#,
        r#"{"track":"item:track-test:0","onto":"camera\\warthog_d_camera"}"#,
    ),
];

/// The camera track provider.
pub struct CameraTracks;

impl Provider for CameraTracks {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::CAMERA_TRACK_READ => read(app, &p),
            m::CAMERA_TRACK_SET => set(app, &p),
            m::CAMERA_TRACK_NEW => new(app, &p),
            m::CAMERA_TRACK_IMPORT => import(app, &p),
            m::CAMERA_TRACK_CHECK => check(app, &p),
            m::CAMERA_TRACK_ASSIGN => assign(app, &p),
            m::CAMERA_TRACK_SELECT => select(app, &p),
            m::CAMERA_TRACK_SCRUB => scrub(&p),
            m::CAMERA_TRACK_PREVIEW => preview(app, &p),
            _ => return None,
        })
    }
}

/// The `track` param, else the open track.
fn which(app: &App, p: &P) -> Result<String, agent_proto::RpcError> {
    match p.opt_str("track")? {
        Some(t) => Ok(t.to_owned()),
        None => app
            .camera_track_opened()
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("track is required when no track is open ({TRACK})"))),
    }
}

/// The editor's state as `camera_track.select` answers it.
pub(crate) fn editor_json() -> Value {
    track::with(|e| {
        json!({
            "open": e.open.as_ref().map(|(id, _)| id.clone()),
            "selected": e.selected,
            "pitch": e.pitch,
            "anchor": e.anchor.map(|a| json!({"position": a.position, "yaw": a.yaw})),
            "live": e.live,
            "undo": e.keys.depth().0,
            "redo": e.keys.depth().1,
            "said": e.said,
        })
    })
}

fn read(app: &mut App, p: &P) -> Reply {
    let name = which(app, p)?;
    let found = app.camera_track_find(&name).map_err(copy_error)?;
    let mut v = found.json();
    v["editor"] = editor_json();
    Ok(v)
}

fn floats<const N: usize>(what: &str, v: &Value) -> Result<[f32; N], agent_proto::RpcError> {
    let bad = || err(code::INVALID_PARAMS, format!("{what}: {N} numbers"));
    let a = v.as_array().filter(|a| a.len() == N).ok_or_else(bad)?;
    let mut out = [0.0f32; N];
    for (o, x) in out.iter_mut().zip(a) {
        *o = x.as_f64().filter(|f| f.is_finite()).ok_or_else(bad)? as f32;
    }
    Ok(out)
}

fn number(what: &str, v: &Value) -> Result<f32, agent_proto::RpcError> {
    v.as_f64()
        .filter(|f| f.is_finite())
        .map(|f| f as f32)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("{what}: a number")))
}

/// One point from `{position, pitch? | orientation?}`.
fn point(what: &str, v: &Value) -> Result<Point, agent_proto::RpcError> {
    let position = floats::<3>(&format!("{what}.position"), &v["position"])?;
    match (v.get("pitch").filter(|x| !x.is_null()), v.get("orientation").filter(|x| !x.is_null())) {
        (Some(d), None) => Ok(Point::at_pitch(position, number(&format!("{what}.pitch"), d)?.to_radians())),
        (None, Some(q)) => Ok(Point { position, orientation: floats::<4>(&format!("{what}.orientation"), q)? }),
        _ => Err(err(code::INVALID_PARAMS, format!("{what}: one of pitch (degrees) or orientation"))),
    }
}

/// The edits a `camera_track.set` names, in the order they apply.
fn edits(p: &P) -> Result<Vec<PointEdit>, agent_proto::RpcError> {
    let mut out = Vec::new();
    if let Some(v) = p.get("points") {
        let list = v.as_array().ok_or_else(|| err(code::INVALID_PARAMS, "points: a list of {position, pitch}"))?;
        let all = list.iter().enumerate().map(|(i, x)| point(&format!("points[{i}]"), x)).collect::<Result<Vec<_>, _>>()?;
        out.push(PointEdit::All(all));
    }
    if let Some(v) = p.get("point") {
        let index = v["index"]
            .as_u64()
            .ok_or_else(|| err(code::INVALID_PARAMS, "point.index: a whole number"))? as usize;
        let position = v.get("position").filter(|x| !x.is_null()).map(|x| floats::<3>("point.position", x)).transpose()?;
        let pitch = v.get("pitch").filter(|x| !x.is_null()).map(|x| number("point.pitch", x)).transpose()?;
        let orientation =
            v.get("orientation").filter(|x| !x.is_null()).map(|x| floats::<4>("point.orientation", x)).transpose()?;
        out.push(PointEdit::One { index, position, pitch, orientation });
    }
    if let Some(v) = p.get("insert") {
        let after = match v.get("after").filter(|x| !x.is_null()) {
            None => None,
            Some(a) => Some(a.as_u64().ok_or_else(|| err(code::INVALID_PARAMS, "insert.after: a whole number"))? as usize),
        };
        out.push(PointEdit::Insert { after });
    }
    if let Some(i) = p.opt_usize("remove")? {
        out.push(PointEdit::Remove(i));
    }
    if let Some(i) = p.opt_usize("swap")? {
        out.push(PointEdit::Swap(i));
    }
    if p.bool("flip")? {
        out.push(PointEdit::Flip);
    }
    Ok(out)
}

fn set(app: &mut App, p: &P) -> Reply {
    if p.bool("undo")? || p.bool("redo")? {
        let redo = p.bool("redo")?;
        let changed = app.camera_track_undo(redo).map_err(copy_error)?;
        let name = which(app, p)?;
        let mut v = app.camera_track_find(&name).map_err(copy_error)?.json();
        v["changed"] = json!(changed);
        v["editor"] = editor_json();
        return Ok(v);
    }
    let name = which(app, p)?;
    let list = edits(p)?;
    if list.is_empty() {
        return Err(err(code::INVALID_PARAMS, "name an edit: points, point, insert, remove, swap, flip, undo or redo"));
    }
    if list.len() > 1 {
        return Err(err(code::INVALID_PARAMS, "one edit a call"));
    }
    let found = app.camera_track_edit(&name, &list[0]).map_err(copy_error)?;
    let mut v = found.json();
    v["editor"] = editor_json();
    Ok(v)
}

fn new(app: &mut App, p: &P) -> Reply {
    app.camera_track_new(p.str("path")?, p.opt_str("package")?, p.opt_str("from")?).map_err(copy_error)
}

fn import(app: &mut App, p: &P) -> Reply {
    let frames = match p.get("frames") {
        None => None,
        Some(v) => Some(
            v.as_array()
                .and_then(|a| a.iter().map(|x| x.as_u64().map(|n| n as usize)).collect::<Option<Vec<_>>>())
                .ok_or_else(|| err(code::INVALID_PARAMS, "frames: a list of frame numbers"))?,
        ),
    };
    let conjugate = match p.get("conjugate") {
        None => None,
        Some(_) => Some(p.bool("conjugate")?),
    };
    let options = ImportOptions {
        node: p.opt_str("node")?.map(str::to_owned),
        marker: p.opt_str("marker")?.map(str::to_owned),
        frames,
        conjugate,
    };
    let file = std::path::PathBuf::from(p.str("file")?);
    app.camera_track_import(&file, &options, p.opt_str("track")?, p.opt_str("path")?, p.opt_str("package")?)
        .map_err(copy_error)
}

fn check(app: &mut App, p: &P) -> Reply {
    let name = which(app, p)?;
    let found = app.camera_track_find(&name).map_err(copy_error)?;
    let c = track::check_json(&found.track.points);
    Ok(json!({
        "track": format!("trak:{}", found.key.path),
        "ok": c["ok"],
        "findings": c["findings"],
        "points": found.track.points.len(),
    }))
}

fn assign(app: &mut App, p: &P) -> Reply {
    app.camera_track_assign(
        p.str("track")?,
        p.str("unit")?,
        p.opt_usize("seat")?,
        p.opt_usize("slot")?.unwrap_or(0),
        p.str("map")?,
        p.opt_str("package")?,
    )
    .map_err(copy_error)
}

fn select(app: &mut App, p: &P) -> Reply {
    if p.bool("close")? {
        track::with(|e| *e = track::Edit::default());
        return Ok(editor_json());
    }
    if let Some(t) = p.opt_str("track")? {
        app.camera_track_open(t).map_err(copy_error)?;
    }
    let open = app.camera_track_opened();
    if open.is_none() && (p.has("point") || p.has("anchor") || p.has("live")) {
        return Err(err(code::REFUSED, "no camera track is open: name one (track)"));
    }
    if let Some(i) = p.opt_usize("point")? {
        let n = track::with(|e| e.track.points.len());
        if i >= n {
            return Err(err(code::INVALID_PARAMS, format!("point {i}: the track has {n} points")));
        }
        track::with(|e| e.selected = Some(i));
    }
    if p.bool("deselect")? {
        track::with(|e| e.selected = None);
    }
    if let Some(a) = p.get("anchor") {
        let anchor = match a.as_str() {
            Some("selection") => app
                .camera_track_anchor_from_selection()
                .ok_or_else(|| err(code::REFUSED, "no placement is selected to ride on"))?,
            Some(other) => return Err(err(code::INVALID_PARAMS, format!("anchor: selection or {{position, yaw}}, not {other:?}"))),
            None => Anchor {
                position: floats::<3>("anchor.position", &a["position"])?,
                yaw: a.get("yaw").filter(|x| !x.is_null()).map(|y| number("anchor.yaw", y)).transpose()?.unwrap_or(0.0),
            },
        };
        track::with(|e| e.anchor = Some(anchor));
    }
    if let Some(onto) = p.opt_str("live")? {
        let key = track::key_of(onto).map_err(|e| err(code::INVALID_PARAMS, e))?;
        track::with(|e| e.live = Some(key.path));
    }
    if p.bool("live_off")? {
        track::with(|e| e.live = None);
    }
    Ok(editor_json())
}

/// The camera at `pitch` degrees on the open track: its offset and, with
/// an anchor, where it stands and looks in World.
pub(crate) fn scrub_at(pitch: f32) -> Value {
    let pitch = pitch.clamp(-90.0, 90.0);
    track::with(|e| {
        e.pitch = pitch;
        let offset = track::sample(&e.track.points, pitch);
        let world = match (offset, e.anchor) {
            (Some(o), Some(a)) => json!({"position": a.world(o), "yaw": a.yaw, "pitch": pitch}),
            _ => Value::Null,
        };
        json!({"pitch": pitch, "offset": offset, "world": world})
    })
}

fn scrub(p: &P) -> Reply {
    let pitch = p.opt_f32("pitch")?.ok_or_else(|| err(code::INVALID_PARAMS, "pitch is required"))?;
    if track::with(|e| e.open.is_none()) {
        return Err(err(code::REFUSED, "no camera track is open: camera_track.select {track} opens one"));
    }
    Ok(scrub_at(pitch))
}

/// The edits that write `points` over the loaded track `onto`.
pub(crate) fn preview_edits(onto: &str, points: &[Point]) -> Vec<Value> {
    points
        .iter()
        .enumerate()
        .flat_map(|(i, p)| {
            [
                json!({"tag": onto, "group": "trak", "path": format!("control_points[{i}].position"), "value": p.position}),
                json!({"tag": onto, "group": "trak", "path": format!("control_points[{i}].orientation"), "value": p.orientation}),
            ]
        })
        .collect()
}

/// `camera_track.preview` of the track `name` onto `onto` (default its own
/// path); `wait` waits for the game to draw past the write.
pub(crate) fn preview_track(app: &mut App, name: &str, onto: Option<&str>, wait: bool) -> Reply {
    let found = app.camera_track_find(name).map_err(copy_error)?;
    let onto = match onto {
        Some(o) => track::key_of(o).map_err(|e| err(code::INVALID_PARAMS, e))?.path,
        None => found.key.path.clone(),
    };
    let points = &found.track.points;
    let n = points.len();
    let findings = ct::check(points);
    if ct::has_error(&findings) {
        let first = findings.iter().find(|f| f.severity == ct::Severity::Error).expect("an error");
        return Err(err(code::REFUSED, format!("the track fails its check: {}", first.why)));
    }
    // The loaded track holds point n - 1 and no point n.
    let probe = json!({"edits": [
        {"tag": onto, "group": "trak", "path": format!("control_points[{}].position", n - 1), "value": [0.0, 0.0, 0.0]},
        {"tag": onto, "group": "trak", "path": format!("control_points[{n}].position"), "value": [0.0, 0.0, 0.0]},
    ]});
    let plan = super::tune::plan_call(app, &P(&probe))?;
    let rows = plan["rows"].as_array().cloned().unwrap_or_default();
    let state = |i: usize| rows.get(i).and_then(|r| r["state"].as_str()).unwrap_or("refused").to_owned();
    if state(0) == "refused" {
        let why = rows.first().and_then(|r| r["why"].as_str()).unwrap_or("no answer");
        return Err(err(code::REFUSED, format!("the game's trak:{onto} has fewer than {n} points, or none is loaded: {why}")));
    }
    if state(1) != "refused" {
        return Err(err(
            code::REFUSED,
            format!("the game's trak:{onto} has more than {n} points: a block does not shrink live (preview onto a track with {n})"),
        ));
    }
    let params = json!({
        "edits": preview_edits(&onto, points),
        "refresh": "auto",
        "wait": wait,
        "label": "camera_track.preview",
    });
    let answer = super::tune::Tune::default().apply(app, &P(&params))?;
    Ok(json!({"track": format!("trak:{}", found.key.path), "onto": onto, "points": n, "tune": answer}))
}

fn preview(app: &mut App, p: &P) -> Reply {
    let name = which(app, p)?;
    preview_track(app, &name, p.opt_str("onto")?, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_writes_each_points_position_and_orientation() {
        let points = [Point::at_pitch([0.5, 0.0, 2.0], -1.0), Point::at_pitch([-3.0, 0.0, 1.0], 0.0)];
        let edits = preview_edits("camera\\warthog_d_camera", &points);
        assert_eq!(edits.len(), 4);
        assert_eq!(edits[2]["path"], "control_points[1].position");
        assert_eq!(edits[3]["path"], "control_points[1].orientation");
        assert_eq!(edits[0]["group"], "trak");
        assert_eq!(edits[2]["value"], json!([-3.0, 0.0, 1.0]));
    }
}
