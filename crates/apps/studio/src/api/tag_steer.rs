//! The Preview's Shape view for the agent API
//! (docs/apps/studio/field-shapes.md): `tag.steer.read` answers the shapes it
//! draws, and `tag.steer.set` changes one as a drag of its ball does.
//! `tag.view`'s `preview` opens the view.

use field_shapes::{Grip, Stage, table};
use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Reply, def, err};
use crate::App;
use crate::app::steer::{Drawn, Entry, entry_of};

pub(super) const READ: MethodDef = def(
    m::TAG_STEER_READ,
    "The numbers of a tag that are shapes over its model, as the Preview's Shape view draws them: those of `entry` (a seat, a target, an attachment that is a light; the one open in the form by default), then those of the tag itself. Each shape has its `means` (turn, tilt, entry, cone, ball, offset), the tag and the `paths` of its fields, what it hangs `from`, and its `parts`: the balls, each with its `part` name, the `path` it changes, its `value` (degrees for an angle, `raw` its radians), the `words` beside it and the place it is `at` in the model's space. `missing` says why one of the entry's is not there, `left_out` which fields of this kind of tag have no shape because nothing says where they are. Changes nothing",
    r#"{"tag":"string|integer","entry?":"string (seats[0])"}"#,
    r#"{"tag":"string","entry":"string|null","shapes":"[{means,tag,paths:[string],from,at:[x,y,z],parts:[{part,path,value,raw,unit,words,at:[x,y,z]}],read_only:string|null}]","missing":"[string]","left_out":"[{field,why}]"}"#,
    r#"{"tag":"weap"}"#,
);

pub(super) const SET: MethodDef = def(
    m::TAG_STEER_SET,
    "Change one number of a shape as a drag of its ball does (tag.steer.read lists them): `path` is any field of the shape, `part` the ball (low and high of a turn or a tilt; radius, angle, reach; x, y, z of an offset), `value` its new number, degrees for an angle or radians with `raw`. One undo step. Refused with the reason when the tag cannot be changed, when the field has no shape and past where the ball goes (an end of a turn does not pass the other)",
    r#"{"tag":"string|integer","path":"string (seats[0].yaw)","part":"low|high|radius|angle|reach|x|y|z","value":"number","raw?":"boolean"}"#,
    r#"{"path":"string","part":"string","value":"number","raw":"number","unit":"degrees|units","words":"string"}"#,
    r#"{"tag":"weap","path":"bounding_radius","part":"radius","value":0.5}"#,
);

fn hex(id: TagId) -> String {
    format!("{:#010x}", id.0)
}

/// The number of `grip`, as its field has it.
fn number(drawn: &Drawn, grip: Grip) -> Option<Value> {
    let raw = drawn.row.stored(&drawn.shape, grip)?;
    let (field, _) = drawn.row.part(grip)?;
    let angle = drawn.shape.is_angle(grip);
    Some(json!({
        "part": grip.id(),
        "path": drawn.paths.get(field),
        "value": if angle { raw.to_degrees() } else { raw },
        "raw": raw,
        "unit": if angle { "degrees" } else { "units" },
        "words": format!("{} {}", drawn.shape.said(grip), drawn.shape.word(grip)),
    }))
}

fn shape(drawn: &Drawn, stage: &Stage) -> Value {
    let parts = drawn.shape.grips().iter().filter_map(|&grip| {
        let mut part = number(drawn, grip)?;
        part["at"] = json!(drawn.shape.grip_at(stage, &drawn.frame, grip));
        Some(part)
    });
    json!({
        "means": drawn.row.means.id(),
        "tag": hex(drawn.tag),
        "paths": drawn.paths,
        "from": drawn.from,
        "at": drawn.frame.at,
        "parts": parts.collect::<Vec<_>>(),
        "read_only": drawn.off,
    })
}

/// The entry open in the form, as the Shape view takes it.
fn open_entry(app: &App, tag: TagId, group: [u8; 4]) -> Option<Entry> {
    let form = &app.tag_fields.form;
    let (list, _) = table::lists(group).find(|(list, _)| form.is_open(tag, list))?;
    Some((list, form.element(tag, list)))
}

pub(super) fn read(app: &mut App, p: &P) -> Reply {
    let id = super::tag_fields::resolve(app, p)?;
    let group = app.shown_tags().tag(id).ok_or_else(|| err(code::REFUSED, "The level has no such tag"))?.group;
    let entry = match p.opt_str("entry")? {
        None => open_entry(app, id, group.0),
        Some(path) => Some(entry_of(group, path).ok_or_else(|| {
            let lists: Vec<&str> = table::lists(group.0).map(|(list, _)| list).collect();
            let has = if lists.is_empty() { "none of its lists have shapes".to_owned() } else { format!("it has {}", lists.join(", ")) };
            err(code::INVALID_PARAMS, format!("entry: an entry of a list, seats[0]; {has}"))
        })?),
    };
    app.model_view.state_for(id);
    let posed = app.model_view_pose(id).map_err(|why| err(code::REFUSED, why))?;
    let stage = Stage::of(posed.visible_bounds());
    let shapes = app.steer_shapes(id, entry, &posed);
    let left_out = table::LEFT_OUT.iter().filter(|(groups, ..)| groups.contains(&group.0));
    Ok(json!({
        "tag": hex(id),
        "entry": entry.map(|(list, n)| format!("{list}[{n}]")),
        "shapes": shapes.drawn.iter().map(|drawn| shape(drawn, &stage)).collect::<Vec<_>>(),
        "missing": shapes.missing,
        "left_out": left_out.flat_map(|(_, fields, why)| fields.iter().map(move |field| json!({ "field": field, "why": why }))).collect::<Vec<_>>(),
    }))
}

pub(super) fn set(app: &mut App, p: &P) -> Reply {
    let id = super::tag_fields::resolve(app, p)?;
    let part = p.str("part")?;
    let grip = Grip::parse(part).filter(|g| *g != Grip::Middle);
    let grip = grip.ok_or_else(|| err(code::INVALID_PARAMS, "part: low, high, radius, angle, reach, x, y or z"))?;
    let value = p.opt_f32("value")?.ok_or_else(|| err(code::INVALID_PARAMS, "value: a number"))?;
    let raw = p.bool("raw")?;
    let refused = |why: String| err(code::REFUSED, why);
    let mut drawn = app.steer_field(id, p.str("path")?).map_err(refused)?;
    let stored = if drawn.shape.is_angle(grip) && !raw { value.to_radians() } else { value };
    drawn.shape = app.steer_shape_set(&drawn, grip, drawn.row.taken(grip, stored)).map_err(refused)?;
    number(&drawn, grip).ok_or_else(|| err(code::REFUSED, "It has no such number"))
}
