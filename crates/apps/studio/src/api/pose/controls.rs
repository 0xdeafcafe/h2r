//! The Pose page's controls as calls (docs/apps/studio/agent-api/
//! agent-api-pose.md): the picker's list, IK and look, the selection, the
//! camera and the page's panels, through the `app::pose` functions the
//! stage's handles and keys call.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{failed, floats, node_of};
use crate::App;
use crate::api::{MethodDef, P, Reply, def, err};
use crate::app::anim::node_label;
use crate::app::pose::{Angle, LeftTab, RightTab, Space, Step, Tool};
use crate::app::pose_catalog;

pub(super) const CHARACTERS: MethodDef = def(
    m::POSE_CHARACTERS,
    "Every map's posable objects as the page's picker lists them, a group per map (the map the Tags tool shows first), each by kind and name: the catalogue is read on a worker map by map, so `reading` is true and `read` below `total` while maps are still read. `query` narrows them as the picker's search does (name and kind)",
    r#"{"query?":"string"}"#,
    r#"{"reading":"boolean","read":"integer","total":"integer","maps":"[{map,characters:[{object,name,group}]}]"}"#,
    "{}",
);
pub(super) const IK: MethodDef = def(
    m::POSE_IK,
    "Reach an arm or a leg as the Move tool's handle on a hand or a foot does: `node` the hand or the foot, `target` [x,y,z] where it goes (model space, as pose.get's `world`), `pole` [x,y,z] where the elbow or knee points (default the limb's last pole, else out through the joint). The upper and lower bones turn, one undo step (Edit > Undo reads \"Undo Move r_hand (IK)\"). `pin` true holds the end where it is while the pelvis or spine moves, false lets it go. REFUSED for a bone that ends no arm or leg",
    r#"{"node":"string|integer","target?":"[x,y,z]","pole?":"[x,y,z]","pin?":"boolean"}"#,
    r#"{"node":"integer","upper":"string","lower":"string","end":"[x,y,z] (where it is now)","pole":"[x,y,z]","pinned":"boolean"}"#,
    r#"{"node":"r_hand","target":[0.1,-0.2,0.5]}"#,
);
pub(super) const LOOK: MethodDef = def(
    m::POSE_LOOK,
    "Turn the head (70 %) and the neck (30 %) as the Look tool does: the face's line swings from the Look point (where it was last put, else in front of the face) to `to` [x,y,z] in model space; one undo step. Without `to`, only where the point is. REFUSED for a skeleton with no head bone",
    r#"{"to?":"[x,y,z]"}"#,
    r#"{"point":"[x,y,z]","head":"string","neck":"string|null"}"#,
    r#"{"to":[0.5,0.3,0.6]}"#,
);
pub(super) const SELECT: MethodDef = def(
    m::POSE_SELECT,
    "Select a bone as a click on the stage or the list does: `node` by name or index, null for none; or `step` from the selected bone as the stage's keys do: parent ([), child (]), previous (Up), next (Down), opposite (Tab). REFUSED for a bone the skeleton lacks",
    r#"{"node?":"string|integer|null","step?":"parent|child|previous|next|opposite"}"#,
    r#"{"selected":"integer|null","name":"string|null"}"#,
    r#"{"node":"arm"}"#,
);
pub(super) const CAMERA: MethodDef = def(
    m::POSE_CAMERA,
    "Move the stage's camera as its buttons and keys do: `view` front, side, three_quarter or back (1 to 4); `frame` character (F) or bone (Shift+F, the selected one); `zoom` a factor (below 1 nearer); `orbit` [yaw, pitch] degrees; `reset` the starting three-quarter view (0). The camera is not on the undo stack",
    r#"{"view?":"front|side|three_quarter|back","frame?":"character|bone","zoom?":"number","orbit?":"[yaw,pitch]","reset?":"boolean"}"#,
    r#"{"yaw":"number (degrees)","pitch":"number (degrees)","zoom":"number","pan":"[x,y,z]"}"#,
    r#"{"view":"front","frame":"character"}"#,
);
pub(super) const PANEL: MethodDef = def(
    m::POSE_PANEL,
    "The page's columns and stage controls: `left` bones or poses, `right` bone or look (the tabs), `right_folded` the right column as its rail (Cmd+Alt+0), `drawer` the left tab open over the stage on a page under 760 wide (null to close), `picker` the character picker, `tool` rotate, move or look (E, W, Q), `space` local or world (X), `bones_hidden` (H). Each is left as it is when not given; the reply is all of them",
    r#"{"left?":"bones|poses","right?":"bone|look","right_folded?":"boolean","drawer?":"bones|poses|null","picker?":"boolean","tool?":"rotate|move|look","space?":"local|world","bones_hidden?":"boolean"}"#,
    r#"{"left":"string","right":"string","right_folded":"boolean","drawer":"string|null","picker":"boolean","tool":"string","space":"string","bones_hidden":"boolean"}"#,
    r#"{"tool":"move","right":"bone"}"#,
);

pub(super) fn characters(app: &mut App, p: &P) -> Reply {
    let query = p.get("query").and_then(Value::as_str).unwrap_or("").to_owned();
    let first = app.shown_map_name().map(str::to_owned);
    let cat = app.pose_catalog();
    let (reading, read, total) = (cat.reading(), cat.maps.len(), cat.total);
    let maps: Vec<Value> = pose_catalog::by_map(&cat.maps, &query, first.as_deref())
        .iter()
        .map(|g| {
            let rows: Vec<Value> =
                g.rows.iter().map(|r| json!({"object": format!("{:#010x}", r.object.0), "name": r.name, "group": r.group})).collect();
            json!({"map": g.map, "characters": rows})
        })
        .collect();
    Ok(json!({"reading": reading, "read": read, "total": total, "maps": maps}))
}

pub(super) fn ik(app: &mut App, p: &P) -> Reply {
    let node = node_of(app, p)?.ok_or_else(|| err(code::INVALID_PARAMS, "node is required"))?;
    let limb = app.pose_limb(node).ok_or_else(|| {
        let name = app.pose_bone_name(node);
        err(code::REFUSED, format!("{name} ends no arm or leg: IK reaches from a hand or a foot"))
    })?;
    if let Some(target) = floats::<3>(p, "target")? {
        app.pose_ik(node, target, floats::<3>(p, "pole")?, None).map_err(failed)?;
    } else if let Some(pole) = floats::<3>(p, "pole")? {
        let at = app.pose_world().map_err(failed)?[node].1;
        app.pose_ik(node, at, Some(pole), None).map_err(failed)?;
    }
    if let Some(on) = p.get("pin").and_then(Value::as_bool) {
        app.pose_pin(node, on).map_err(failed)?;
    }
    let world = app.pose_world().map_err(failed)?;
    let pole = app.pose_pole(limb).map_err(failed)?;
    let nodes = app.pose_nodes().map_err(failed)?;
    Ok(json!({
        "node": node,
        "upper": node_label(nodes, limb.upper),
        "lower": node_label(nodes, limb.lower),
        "end": world[node].1,
        "pole": pole,
        "pinned": app.pose.pins.iter().any(|p| p.end == node),
    }))
}

pub(super) fn look(app: &mut App, p: &P) -> Reply {
    let nodes = app.pose_nodes().map_err(failed)?;
    let (head, neck) = crate::app::pose_ik::head_and_neck(nodes).ok_or_else(|| err(code::REFUSED, "the skeleton has no head bone"))?;
    let (head, neck) = (node_label(nodes, head), neck.map(|n| node_label(nodes, n)));
    if let Some(to) = floats::<3>(p, "to")? {
        app.pose_look(to, None).map_err(failed)?;
    }
    let point = app.pose_look_point().map_err(failed)?;
    Ok(json!({"point": point, "head": head, "neck": neck}))
}

pub(super) fn select(app: &mut App, p: &P) -> Reply {
    if let Some(step) = p.get("step").and_then(Value::as_str) {
        let step = match step {
            "parent" => Step::Parent,
            "child" => Step::Child,
            "previous" => Step::Previous,
            "next" => Step::Next,
            "opposite" => Step::Opposite,
            other => return Err(err(code::INVALID_PARAMS, format!("step: parent, child, previous, next or opposite, not {other}"))),
        };
        app.pose_select_step(step).map_err(failed)?;
    } else if p.get("node").is_some() {
        let node = node_of(app, p)?;
        app.pose_select(node).map_err(failed)?;
    }
    let selected = app.pose.selected;
    Ok(json!({"selected": selected, "name": selected.map(|n| app.pose_bone_name(n))}))
}

pub(super) fn camera(app: &mut App, p: &P) -> Reply {
    app.pose_character().map_err(failed)?;
    if p.bool("reset")? {
        app.pose.view.reset();
    }
    if let Some(v) = p.get("view").and_then(Value::as_str) {
        let angle = Angle::parse(v).ok_or_else(|| err(code::INVALID_PARAMS, format!("view: front, side, three_quarter or back, not {v}")))?;
        app.pose.view.turn_to(angle);
    }
    match p.get("frame").and_then(Value::as_str) {
        None => {}
        Some("character") => {
            let bounds = app.pose_picture().ok().and_then(|f| f.pose.model.and_then(|m| m.bounds));
            app.pose.view.frame(bounds);
        }
        Some("bone") => {
            let node = app.pose.selected.ok_or_else(|| err(code::REFUSED, "no bone is selected to frame"))?;
            let at = app.pose_world().map_err(failed)?[node].1;
            app.pose.view.frame_on(at, BONE_FRAME);
        }
        Some(other) => return Err(err(code::INVALID_PARAMS, format!("frame: character or bone, not {other}"))),
    }
    if let Some(z) = p.get("zoom").and_then(Value::as_f64) {
        app.pose.view.zoom_by(z as f32);
    }
    if let Some([yaw, pitch]) = floats::<2>(p, "orbit")? {
        app.pose.view.yaw = yaw.to_radians();
        app.pose.view.pitch = pitch.to_radians().clamp(-1.45, 1.45);
    }
    let v = &app.pose.view;
    Ok(json!({"yaw": v.yaw.to_degrees(), "pitch": v.pitch.to_degrees(), "zoom": v.zoom, "pan": v.pan}))
}

/// How much round a bone Shift+F frames, model units.
pub const BONE_FRAME: f32 = 0.12;

pub(super) fn panel(app: &mut App, p: &P) -> Reply {
    let word = |key: &str| p.get(key).and_then(Value::as_str);
    let bad = |key: &str, want: &str, v: &str| err(code::INVALID_PARAMS, format!("{key}: {want}, not {v}"));
    let panels = &mut app.pose.panels;
    if let Some(v) = word("left") {
        panels.left = left_tab(v).ok_or_else(|| bad("left", "bones or poses", v))?;
    }
    if let Some(v) = word("right") {
        panels.right = match v {
            "bone" => RightTab::Bone,
            "look" => RightTab::Look,
            _ => return Err(bad("right", "bone or look", v)),
        };
    }
    if let Some(on) = p.get("right_folded").and_then(Value::as_bool) {
        panels.right_folded = on;
    }
    match p.get("drawer") {
        None => {}
        Some(Value::Null) => panels.drawer = None,
        Some(v) => {
            let v = v.as_str().unwrap_or("");
            panels.drawer = Some(left_tab(v).ok_or_else(|| bad("drawer", "bones, poses or null", v))?);
        }
    }
    if let Some(open) = p.get("picker").and_then(Value::as_bool) {
        app.pose.characters.open = open;
    }
    if let Some(v) = word("tool") {
        app.pose.tool = Tool::parse(v).ok_or_else(|| bad("tool", "rotate, move or look", v))?;
    }
    if let Some(v) = word("space") {
        app.pose.space = match v {
            "local" => Space::Local,
            "world" => Space::World,
            _ => return Err(bad("space", "local or world", v)),
        };
    }
    if let Some(on) = p.get("bones_hidden").and_then(Value::as_bool) {
        app.pose.bones_hidden = on;
    }
    Ok(panel_json(app))
}

fn left_tab(v: &str) -> Option<LeftTab> {
    match v {
        "bones" => Some(LeftTab::Bones),
        "poses" => Some(LeftTab::Poses),
        _ => None,
    }
}

pub(super) fn panel_json(app: &App) -> Value {
    let p = &app.pose.panels;
    let tab = |t: LeftTab| t.label().to_ascii_lowercase();
    json!({
        "left": tab(p.left),
        "right": p.right.label().to_ascii_lowercase(),
        "right_folded": p.right_folded,
        "drawer": p.drawer.map(tab),
        "picker": app.pose.characters.open,
        "tool": app.pose.tool.name(),
        "space": if app.pose.space == Space::World { "world" } else { "local" },
        "bones_hidden": app.pose.bones_hidden,
    })
}
