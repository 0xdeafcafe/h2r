//! `scenario.*`: the placement blocks of the open map, read and edited
//! through the same actions as the outliner, inspector and gizmo.

use agent_proto::RpcError;
use map::{FourCC, TagId};
use scenario_edit::layout::{self, FieldType, Role};
use scenario_edit::{BlockKind, LabelKind, Scenario, TagRef, Value as FieldValue};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::params::{block_name, vec3};
use super::{P, Reply, err};
use crate::App;
use crate::app::modeling::UNVERIFIED_REFUSAL;
use crate::app::{Action, Refused};

/// The open map's scenario, or NO_DOCUMENT.
pub fn open(app: &App) -> Result<&Scenario, RpcError> {
    app.session.scenario().ok_or_else(|| {
        err(
            code::NO_DOCUMENT,
            "no map is open: source.open a map, or doc.open {\"map\": ...}",
        )
    })
}

/// An [`App::perform`] refusal as an API error.
pub fn refused(r: Refused) -> RpcError {
    match r {
        Refused::Unsaved(_) => err(code::UNSAVED, r.to_string()),
        Refused::Failed(e) if e.contains("refused") || e.contains("read-only") || e.contains(UNVERIFIED_REFUSAL) => {
            err(code::REFUSED, e)
        }
        Refused::Failed(e) if e.contains("I/O") || e.contains("os error") => err(code::FAILED, e),
        Refused::Failed(e) => err(code::INVALID_PARAMS, e),
    }
}

pub fn tag_id(id: TagId) -> String {
    format!("{:#010x}", id.0)
}

pub fn group_text(g: FourCC) -> String {
    g.to_string().trim_end().to_owned()
}

/// A tag reference as JSON: `null` for none.
pub fn tag_ref_json(s: &Scenario, r: TagRef) -> Value {
    if r.is_none() {
        return Value::Null;
    }
    json!({
        "id": tag_id(r.id),
        "group": group_text(r.group),
        "name": s.tags.get(&r.id).and_then(|t| t.name.clone()),
    })
}

pub fn value_json(s: &Scenario, v: FieldValue) -> Value {
    match v {
        FieldValue::Int(i) => json!(i),
        FieldValue::Float(f) => json!(f),
        FieldValue::Vec3(v) => json!(v),
        FieldValue::Tag(r) => tag_ref_json(s, r),
    }
}

/// A tag id from `0x...` text or a number.
pub fn parse_tag_id(v: &Value) -> Option<TagId> {
    match v {
        Value::Number(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()).map(TagId),
        Value::String(s) => {
            let h = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X"))?;
            u32::from_str_radix(h, 16).ok().map(TagId)
        }
        _ => None,
    }
}

/// JSON as the field's value type. The scenario checks ranges, palettes
/// and tag groups when the edit is applied.
pub fn field_value(
    s: &Scenario,
    kind: BlockKind,
    field: &str,
    v: &Value,
) -> Result<FieldValue, RpcError> {
    let def = layout::block(kind)
        .fields
        .iter()
        .find(|f| f.name == field)
        .ok_or_else(|| {
            err(
                code::INVALID_PARAMS,
                crate::app::commands::field_name(kind, field).unwrap_err(),
            )
        })?;
    let bad = |want: &str| {
        err(
            code::INVALID_PARAMS,
            format!("{field} is {:?}: expected {want}, not {v}", def.ty),
        )
    };
    Ok(match def.ty {
        FieldType::U8 | FieldType::I16 | FieldType::U16 | FieldType::U32 => {
            FieldValue::Int(v.as_i64().ok_or_else(|| bad("a whole number"))?)
        }
        FieldType::F32 => FieldValue::Float(
            v.as_f64()
                .filter(|f| f.is_finite())
                .ok_or_else(|| bad("a finite number"))? as f32,
        ),
        FieldType::Vec3 => FieldValue::Vec3(vec3(field, v)?),
        FieldType::TagRef => {
            if v.is_null() {
                FieldValue::Tag(TagRef::NONE)
            } else {
                let id = parse_tag_id(v.get("id").unwrap_or(v))
                    .ok_or_else(|| bad("{\"id\": \"0x...\"}, an id, or null"))?;
                let info = s.tags.get(&id).ok_or_else(|| {
                    err(
                        code::REFUSED,
                        format!("{field}: tag {} is not in this map", tag_id(id)),
                    )
                })?;
                FieldValue::Tag(TagRef {
                    group: info.group,
                    id,
                })
            }
        }
    })
}

fn role_name(r: Role) -> &'static str {
    match r {
        Role::Position => "position",
        Role::Rotation => "rotation",
        Role::Facing => "facing",
        Role::PaletteIndex => "palette_index",
        Role::Scale => "scale",
        Role::Plain => "plain",
    }
}

fn entry_json(s: &Scenario, kind: BlockKind, index: usize) -> Value {
    let mut v = json!({
        "block": block_name(kind),
        "index": index,
        "label": crate::app::tag_api::placement_label(s, kind, index),
    });
    if let Some(f) = layout::block(kind).role(Role::Position)
        && let Ok(p) = s.get(kind, index, f.name)
    {
        v["position"] = value_json(s, p);
    }
    v
}

pub fn get_json(s: &Scenario, kind: BlockKind, index: usize) -> Value {
    let mut fields = serde_json::Map::new();
    for f in layout::block(kind).fields {
        if let Ok(v) = s.get(kind, index, f.name) {
            fields.insert(f.name.to_owned(), value_json(s, v));
        }
    }
    let mut v = entry_json(s, kind, index);
    v["tag"] = s
        .object_tag(kind, index)
        .map(|r| tag_ref_json(s, r))
        .unwrap_or(Value::Null);
    v["named"] = json!(s.names_of(kind, index).len());
    v["fields"] = Value::Object(fields);
    // What the source map gave each field (Reset in the Properties panel);
    // null for a placement added since the map was opened.
    let shipped: serde_json::Map<String, Value> = layout::block(kind)
        .fields
        .iter()
        .filter_map(|f| Some((f.name.to_owned(), value_json(s, s.shipped(kind, index, f.name)?))))
        .collect();
    v["shipped"] = if shipped.is_empty() { Value::Null } else { Value::Object(shipped) };
    v
}

/// `scenario.group`: the netgame flags that share flag `index`'s
/// identifier, what the identifier means for its type, and the next free
/// one; with `select`, the group becomes the selection.
fn group(app: &mut App, p: &P) -> Reply {
    let (block, index) = p.entry(app)?;
    if block != BlockKind::NetgameFlags {
        return Err(err(code::INVALID_PARAMS, "block: only netgame_flags have groups"));
    }
    let s = open(app)?;
    let ty = s.get(block, index, "type").ok().and_then(FieldValue::as_int).unwrap_or(-1);
    let id = s.get(block, index, "identifier").ok().and_then(FieldValue::as_int).unwrap_or(-1);
    let members = s.flag_group(index);
    let next_free = s.next_free_identifier(ty);
    let meaning = crate::app::props::identifier_meaning(ty);
    let at = members.iter().position(|&i| i == index);
    if p.bool("select")? {
        let all = members.iter().map(|&i| (block, i)).collect();
        perform(app, Action::SelectMany(all))?;
    }
    Ok(json!({
        "type": ty,
        "identifier": id,
        "meaning": meaning,
        "members": members,
        "position": at,
        "next_free": next_free,
        "selected": app.session.selection().len(),
    }))
}

/// Runs a scenario action for the API.
fn perform(app: &mut App, a: Action) -> Result<Vec<String>, RpcError> {
    app.perform(a, false).map_err(refused)
}

pub fn call(app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::SCENARIO_BLOCKS => {
            let s = open(app)?;
            Ok(Value::Array(
                layout::BLOCKS
                    .iter()
                    .map(|b| {
                        let block = s.block(b.kind);
                        json!({
                            "block": block_name(b.kind),
                            "label": b.label,
                            "count": block.len(),
                            "capacity": block.capacity(),
                            "stride": b.stride,
                            "palette": block.palette.len(),
                            "max_count": b.max_count,
                            "fields": b.fields.iter().map(|f| json!({
                                "name": f.name,
                                "type": format!("{:?}", f.ty).to_ascii_lowercase(),
                                "role": role_name(f.role),
                                "editable": f.editable,
                                "offset": f.offset,
                            })).collect::<Vec<_>>(),
                            "add_refusal": app.session.add_refusal(b.kind),
                            "remove_refusal": app.session.remove_refusal(b.kind),
                        })
                    })
                    .collect(),
            ))
        }
        m::SCENARIO_LIST => {
            let s = open(app)?;
            let kinds: Vec<BlockKind> = match p.has("block") {
                true => vec![p.block()?],
                false => layout::BLOCKS.iter().map(|b| b.kind).collect(),
            };
            Ok(Value::Array(
                kinds
                    .into_iter()
                    .flat_map(|k| (0..s.block(k).len()).map(move |i| (k, i)))
                    .map(|(k, i)| entry_json(s, k, i))
                    .collect(),
            ))
        }
        m::SCENARIO_GET => {
            let (kind, index) = p.entry(app)?;
            Ok(get_json(open(app)?, kind, index))
        }
        m::SCENARIO_SET => {
            let (block, index) = p.entry(app)?;
            let field = p.str("field")?;
            let value = field_value(
                open(app)?,
                block,
                field,
                p.get("value").unwrap_or(&Value::Null),
            )?;
            perform(
                app,
                Action::SetField {
                    block,
                    index,
                    field: field.to_owned(),
                    value,
                    merge: None,
                },
            )?;
            let s = open(app)?;
            Ok(
                json!({ "value": value_json(s, s.get(block, index, field).map_err(|e| err(code::FAILED, e.to_string()))?) }),
            )
        }
        m::SCENARIO_ADD if p.opt_str("block")? == Some("label") => add_label(app, p),
        m::SCENARIO_ADD => {
            let kind = p.block()?;
            add(app, kind, p.opt_usize("like")?, p.opt_vec3("position")?)
        }
        m::SCENARIO_DUPLICATE => {
            let (kind, index) = p.entry(app)?;
            add(app, kind, Some(index), None)
        }
        m::SCENARIO_MOVE => {
            let (block, index) = p.entry(app)?;
            let position = p.vec3("position")?;
            perform(
                app,
                Action::MovePlacement {
                    block,
                    index,
                    position,
                    ypr: p.opt_vec3("ypr")?,
                },
            )?;
            Ok(json!({ "position": position }))
        }
        m::SCENARIO_DELETE => {
            let (kind, index) = p.entry(app)?;
            if let Some(why) = app.session.remove_refusal(kind) {
                return Err(err(code::REFUSED, why));
            }
            perform(app, Action::DeleteEntry(kind, index))?;
            Ok(json!({ "removed": true }))
        }
        m::SCENARIO_SELECT => {
            if p.has("tag") {
                if p.has("block") || p.has("index") || p.has("focus") {
                    return Err(err(code::INVALID_PARAMS, "tag cannot be combined with block, index or focus"));
                }
                let tag = super::nav::open_tag(app, p)?;
                perform(app, Action::Navigate(crate::app::NavAction::SelectTag(tag)))?;
                return Ok(json!({"selected": super::nav::selection_json(app.selection())}));
            }
            let sel = if p.has("block") {
                Some(p.entry(app)?)
            } else {
                None
            };
            perform(app, Action::Select(sel))?;
            if sel.is_some() && p.bool("focus")? {
                perform(app, Action::FocusSelected)?;
            }
            Ok(json!({
                "selected": app.session.selected().map(|(k, i)| json!({"block": block_name(k), "index": i})),
            }))
        }
        m::SCENARIO_GROUP => group(app, p),
        m::SCENARIO_FIX_FLAGS => {
            let fixed = open(app)?.left_out_flags();
            perform(app, Action::FixLeftOutFlags)?;
            Ok(json!({"fixed": fixed}))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

/// `volume.*`: the trigger volumes, read and selected (read only until
/// they are edited as placements are; docs/apps/studio/editor.md).
/// One `volume.list` row.
fn volume_row(v: &scenario_edit::volumes::Volumes, i: usize) -> Value {
    use scenario_edit::volumes::{Holder, VolumeKind};
    let t = &v.triggers[i];
    let named_by: Vec<Value> = v
        .holders(i)
        .into_iter()
        .map(|h| match h {
            Holder::Kill(index) => json!({"kind": "kill", "index": index}),
            Holder::BspSwitch { index, from, to } => json!({
                "kind": "bsp_switch", "index": index, "from": from, "to": to,
            }),
        })
        .collect();
    json!({
        "index": i,
        "name": t.name,
        "label": v.label(i),
        "kinds": v.kinds(i).into_iter().map(VolumeKind::name).collect::<Vec<_>>(),
        "origin": t.frame.origin,
        "forward": t.frame.forward,
        "up": t.frame.up,
        "size": t.frame.size,
        "center": t.frame.center().filter(|_| t.in_world()),
        "parent": t.parent,
        "world": t.in_world(),
        "named_by": named_by,
    })
}

/// The box `volume.set` and `volume.add` describe: `forward`, `up` and
/// `size` over `base`'s, then the corner `origin` when given, else the
/// centre `center` (or `base`'s centre).
fn volume_frame(
    p: &P,
    base: &scenario_edit::volumes::Frame,
) -> Result<scenario_edit::volumes::Frame, RpcError> {
    use scenario_edit::volumes::Frame;
    let bad = || {
        err(
            code::INVALID_PARAMS,
            "the box needs a finite origin, a positive size and forward and up that are not parallel",
        )
    };
    let forward = p.opt_vec3("forward")?.unwrap_or(base.forward);
    let up = p.opt_vec3("up")?.unwrap_or(base.up);
    let size = p.opt_vec3("size")?.unwrap_or(base.size);
    let frame = match (p.opt_vec3("origin")?, p.opt_vec3("center")?) {
        (Some(_), Some(_)) => {
            return Err(err(code::INVALID_PARAMS, "give origin or center, not both"));
        }
        (Some(origin), None) => Frame {
            origin,
            forward,
            up,
            size,
        }
        .squared(),
        (None, center) => {
            let center = center.or_else(|| base.center()).ok_or_else(bad)?;
            Frame::around(center, forward, up, size)
        }
    };
    frame.ok_or_else(bad)
}

pub fn volume(app: &mut App, method: &str, p: &P) -> Reply {
    use scenario_edit::volumes::VolumeKind;
    match method {
        m::VOLUME_LIST => {
            let kind = match p.opt_str("kind")? {
                Some(name) => Some(VolumeKind::from_name(name).ok_or_else(|| {
                    err(
                        code::INVALID_PARAMS,
                        format!("kind: trigger, kill or bsp_switch, not {name:?}"),
                    )
                })?),
                None => None,
            };
            let v = &open(app)?.volumes;
            let mut rows: Vec<Value> = (0..v.triggers.len())
                .filter(|&i| kind.is_none_or(|k| v.kinds(i).contains(&k)))
                .map(|i| volume_row(v, i))
                .collect();
            if p.bool("reach")? {
                if p.bool("wait")? {
                    app.want_bot_nav();
                    app.wait_bot_nav();
                }
                for row in &mut rows {
                    let index = row["index"].as_u64().unwrap_or_default() as usize;
                    let Some(reach) = app.volume_reach(index) else { continue };
                    row["reach"] = json!({"answer": reach.id(), "says": reach.words()});
                }
            }
            let v = &open(app)?.volumes;
            Ok(json!({
                "volumes": rows,
                "kill_triggers": v.kills.len(),
                "bsp_switches": v.switches.len(),
                "selected": app.session.selected_volume(),
                "error": v.error,
            }))
        }
        m::VOLUME_SELECT => {
            let count = open(app)?.volumes.triggers.len();
            let index = p.opt_usize("index")?;
            if let Some(i) = index.filter(|&i| i >= count) {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("no trigger volume {i} (the map has {count})"),
                ));
            }
            let face = p.opt_usize("face")?;
            if let Some(side) = face {
                let Some(i) = index.filter(|_| side < 6) else {
                    return Err(err(code::INVALID_PARAMS, "face needs a volume index and a side from 0 to 5"));
                };
                let trigger = &open(app)?.volumes.triggers[i];
                if !trigger.in_world() || trigger.frame.axes().is_none() {
                    return Err(err(code::REFUSED, "This volume has no fixed box in the level"));
                }
            }
            perform(app, Action::SelectVolume(index))?;
            app.world.picked_face = index.zip(face).map(|(i, side)| (app.session.world_rev(), i, side));
            if index.is_some() && p.bool("focus")? {
                perform(app, Action::FocusSelected)?;
            }
            Ok(json!({ "selected": app.session.selected_volume() }))
        }
        m::VOLUME_SET => {
            let index = p.usize("index")?;
            let s = open(app)?;
            let Some(base) = s.volumes.triggers.get(index).map(|t| t.frame) else {
                let count = s.volumes.triggers.len();
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("no trigger volume {index} (the map has {count})"),
                ));
            };
            if let Some(why) = s.volume_refusal(VolumeKind::Trigger) {
                return Err(err(code::REFUSED, why));
            }
            let frame = volume_frame(p, &base)?;
            perform(
                app,
                Action::SetVolumeFrame {
                    index,
                    frame,
                    merge: None,
                },
            )?;
            Ok(json!({ "volume": volume_row(&open(app)?.volumes, index) }))
        }
        m::VOLUME_ADD => {
            let kill = p.bool("kill")?;
            let s = open(app)?;
            let kinds: &[VolumeKind] = if kill {
                &[VolumeKind::Trigger, VolumeKind::Kill]
            } else {
                &[VolumeKind::Trigger]
            };
            for &kind in kinds {
                if let Some(why) = app.session.volume_add_refusal(kind) {
                    let block = s.volume_block(kind);
                    let mut e = err(code::REFUSED, format!("{}: {why}", kind.noun()));
                    e.data = Some(json!({
                        "kind": kind.name(),
                        "count": block.len(),
                        "capacity": block.capacity(),
                    }));
                    return Err(e);
                }
            }
            // A small box at the camera focus, unless the params say.
            let frame = volume_frame(p, &app.session.new_volume_frame())?;
            let index = s.volume_block(VolumeKind::Trigger).len();
            let kill_index = kill.then(|| s.volume_block(VolumeKind::Kill).len());
            perform(
                app,
                Action::AddVolume {
                    frame: Some(frame),
                    kill,
                },
            )?;
            Ok(json!({
                "index": index,
                "kill_trigger": kill_index,
                "volume": volume_row(&open(app)?.volumes, index),
            }))
        }
        m::VOLUME_LINK_KILL => {
            let index = p.usize("volume")?;
            let volumes = &open(app)?.volumes;
            if index >= volumes.triggers.len() {
                return Err(err(code::INVALID_PARAMS, format!("no trigger volume {index}")));
            }
            let kill = volumes.kills.len();
            perform(app, Action::LinkKill(index))?;
            Ok(json!({ "index": kill }))
        }
        m::VOLUME_LINK_BSP => {
            let switch = open(app)?.volumes.switches.len();
            let index = |name| {
                i16::try_from(p.usize(name)?)
                    .map_err(|_| err(code::INVALID_PARAMS, format!("{name}: index exceeds 32767")))
            };
            let link = scenario_edit::volumes::BspSwitch {
                volume: index("volume")?,
                from: index("from")?,
                to: index("to")?,
            };
            perform(app, Action::LinkBsp(link))?;
            Ok(json!({ "index": switch }))
        }
        m::VOLUME_REMOVE => {
            let kind = match p.opt_str("kind")? {
                None | Some("trigger") => VolumeKind::Trigger,
                Some("kill") => VolumeKind::Kill,
                Some(other) => {
                    return Err(err(
                        code::INVALID_PARAMS,
                        format!("kind: trigger or kill, not {other:?}"),
                    ));
                }
            };
            let index = p.usize("index")?;
            let count = open(app)?.volume_block(kind).len();
            if index >= count {
                return Err(err(
                    code::INVALID_PARAMS,
                    format!("no {} {index} (the map has {count})", kind.noun()),
                ));
            }
            if let Some(why) = app.session.volume_remove_refusal(kind, index) {
                let mut e = err(code::REFUSED, why);
                if kind == VolumeKind::Trigger {
                    let holders = open(app)?.volumes.holders(index);
                    e.data = Some(json!({
                        "named_by": holders.iter().map(|h| json!({
                            "kind": h.kind().name(),
                            "index": h.index(),
                        })).collect::<Vec<_>>(),
                    }));
                }
                return Err(e);
            }
            perform(app, Action::RemoveVolume(kind, index))?;
            let s = open(app)?;
            Ok(json!({
                "removed": {"kind": kind.name(), "index": index},
                "triggers": s.volumes.triggers.len(),
                "kill_triggers": s.volumes.kills.len(),
                "selected": app.session.selected_volume(),
            }))
        }
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

/// Adds a placement: refused first where the block can't grow safely or
/// takes no new entries. The editor puts a new entry (or a copy) at the
/// camera focus; at `position`, the focus is moved there for the add and
/// back after, so the add stays one undo step.
pub fn add(
    app: &mut App,
    kind: BlockKind,
    like: Option<usize>,
    position: Option<[f32; 3]>,
) -> Reply {
    let s = open(app)?;
    if let Some(i) = like
        && i >= s.block(kind).len()
    {
        return Err(err(
            code::INVALID_PARAMS,
            format!("{} has no entry {i} to copy", block_name(kind)),
        ));
    }
    if let Some(why) = app.session.add_refusal(kind) {
        let mut e = err(code::REFUSED, format!("{}: {why}", block_name(kind)));
        e.data = Some(json!({
            "count": s.block(kind).len(),
            "capacity": s.block(kind).capacity(),
        }));
        return Err(e);
    }
    let index = s.block(kind).len();
    let keep = app.session.camera().target;
    if let Some(p) = position {
        app.session.camera_mut().target = p;
    }
    let action = match like {
        Some(i) => Action::DuplicateEntry(kind, i),
        None => Action::Add(kind),
    };
    let r = perform(app, action);
    app.session.camera_mut().target = keep;
    r?;
    Ok(json!({ "index": index }))
}

/// `scenario.add {block: "label"}`: the label the Scene tab's AI and
/// objectives group places, by the same action.
fn add_label(app: &mut App, p: &P) -> Reply {
    let text = p.str("label")?;
    let kind = LabelKind::of(text).ok_or_else(|| {
        let names: Vec<_> = LabelKind::ALL.iter().map(|l| l.text()).collect();
        err(
            code::INVALID_PARAMS,
            format!("label: {} (not {text:?})", names.join(", ")),
        )
    })?;
    let team = p.opt_u64("team")?.unwrap_or(0);
    let phase = p.opt_u64("phase")?.unwrap_or(0);
    let team = u8::try_from(team)
        .ok()
        .filter(|t| *t < 2)
        .ok_or_else(|| err(code::INVALID_PARAMS, "team: 0 (red) or 1 (blue)"))?;
    let phase = u16::try_from(phase)
        .map_err(|_| err(code::INVALID_PARAMS, "phase: 0 to 65535"))?;
    let s = open(app)?;
    if let Some(why) = app.session.add_refusal(BlockKind::NetgameFlags) {
        let mut e = err(code::REFUSED, format!("label: {why}"));
        e.data = Some(json!({
            "count": s.block(BlockKind::NetgameFlags).len(),
            "capacity": s.block(BlockKind::NetgameFlags).capacity(),
        }));
        return Err(e);
    }
    let at = p.opt_vec3("position")?.unwrap_or(app.session.camera().target);
    let index = s.block(BlockKind::NetgameFlags).len();
    perform(
        app,
        Action::PlaceLabelAt {
            kind,
            at,
            facing: p.opt_f32("facing")?.unwrap_or(0.0),
            team,
            phase,
        },
    )?;
    Ok(json!({ "index": index }))
}
