//! `model.wrap.read` and `model.wrap.set`: how the pictures of a model's
//! materials lie on it, and changes of that (`app/model_view/laid.rs`,
//! `app/model_view/wrap_edit.rs`; docs/apps/studio/design/model.md, "Wrap").
use std::collections::BTreeSet;

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::edit_lines::tag_ref;
use crate::app::tag_api::lookup;
use crate::app::frame::plural;
use crate::app::model_view::laid::{Laid, Made, Sheet, others};
use crate::app::model_view::laid::points::project::Seen;
use crate::app::model_view::wrap_edit::{Done, WrapOp};
use crate::app::model_view::wrap_paint::{MOST_ROOM, Paint};

/// The provider.
#[derive(Default)]
pub struct ModelWrap;

/// The faces of a place that are listed.
const MOST: usize = 256;
/// A picture that does not read is a square of this many pixels.
const BLANK: [u32; 2] = [256; 2];

const READ: MethodDef = def(
    m::MODEL_WRAP_READ,
    "How a picture of one of a model's materials lies on what the picture of the model shows. materials lists each material that is drawn, by its element in the render model, with its shader and the pictures of it that lie on the faces: repeats is how often one goes across and down and starts where, both null while the shader doesn't say. A model's corners have one place on a picture each, so every picture of a material uses the same. lies is about one picture: material (default the first with one) and its picture by name (default the first): its size in pixels, the faces that show it, the pieces they hang together in, and stretch, how wide its pixels are where they are narrowest and widest beside the usual. check is what the Wrap bench says of it: far, the faces whose pixels are over twice as wide or as narrow as usual; nowhere, the faces with no room on the picture; over, the pieces a little past its edge and by how many pixels; around, the faces of pieces that go round the picture, which is no fault; and places, how many places the pieces lie on. at, a place on the picture from 0 to 1, adds the faces that lie there. corners, some of its faces, adds where the three corners of each lie, in pixels. worn (default false) adds who else wears the pictures of the material that lie on it once, which model.wrap.set paints for them too: models by name, whether surfaces of the level do, and own_off, why model.wrap.set can't give it pictures of its own (op picture). two, for a weapon with a model in the player's hands and another for everyone else, says which of them all this is about (model.view's shows changes it), the other one, whether both wear a picture in the same way, and match_off, why model.wrap.set can't lay the other as this one is (op match)",
    r#"{"tag":"string (hlmt, mode, vehi, bipd, weap or another object)","material?":"integer","picture?":"string","at?":"[number,number]","corners?":"[integer]","worn?":"bool"}"#,
    r#"{"materials":"[{material,shader,pictures:[{name,bitmap,image,repeats:[x,y]|null,starts:[x,y]|null}]}]","lies":"{material,picture,size,faces,pieces,stretch:[least,most],check:{far:[integer],nowhere:[integer],over:[{faces:[integer],pixels}],around:[integer],places},at?:[integer],corners?:[[[x,y]]]}|null","worn?":"{models:[string],level:bool,own_off:string|null}","two":"{shows:hands|held,other:tag,same_picture:bool|null,picture_off:string|null,other_faces:integer|null,faces_off:string|null,match_off:string|null}|null"}"#,
    r#"{"tag":"bipd:invented\\stickman"}"#,
);

const SET: MethodDef = def(
    m::MODEL_WRAP_SET,
    "Changes how the pictures of one of a model's materials lie on it, as one step of Undo with what it paints, which doc.undo {\"doc\":\"model\"} takes back. material and picture are as in model.wrap.read, and faces its numbers for them; whole takes every piece one of them is in. corners instead moves, turns or sizes points alone, each as [face, corner from 0 to 2]: every face of the piece that has the point there stretches after it. op: move by [across,down] pixels; turn by degrees, clockwise, and size by [across,down] times, about the middle of them; mirror, left to right; straighten, the least turn that lines their longest side up; flat, laid out again from the model as sharp as the rest; own, to room nothing lies on; pack, every piece of the material beside the others and beside what the model's other materials show on the same picture, at the size they are (it takes no faces). When that has no room it is refused, saying how wide they would be there and on a picture of the material's own (op picture, then pack); smaller true packs them all the same; even, the same with the pieces faces are of made as sharp as usual there, or by times that (0.1 to 4), or all of them with no faces; cut, along the sides that go from corners to the next corner of their faces, so what is cut off is a piece of its own though nothing moves yet; join, the smaller piece laid along the larger at those sides, where both are one edge of the model. pin, corners stay where they are, or may move again when all of them are pinned: flat brings what it lays out to them; ahead, sides and round lay faces out as they are seen: from where they look to, each from the side it looks to, or all round. picture, with nothing but material: a copy of each picture that lies on it once and that other models or other materials of this one show, as it is painted, that it alone shows; refused while its material is on another model or the level, but for the other of a weapon's two models, which shows the copy too. wear, with material, picture and bitmap: the material shows that bitmap where it shows picture, and so does all that has the material. match, with nothing but tag: the other of a weapon's two models (model.wrap.read's two) is laid as the one that shows is, where that was moved since the level was opened, and the pictures stay. A cut nothing was moved at, and pins, are kept while the level is open. Every picture of the material lies the same way. paint (default true) takes what is painted along: what the faces showed is painted where they go, on every picture they share, in the same step, with room rings of pixels round it (0 to 16, default 2), and what other faces of the model show is not painted over; false, and they show what is painted where they go. faces are what they are called after it, and said what there is to know of the pictures: one that repeats is not painted, and pixels others show are left. Refused when a picture can't be painted and paint is not false. Refused for a shape in a file every level shares, and with no level open to edit",
    r#"{"tag":"string (hlmt, mode, vehi, bipd, weap or another object)","material?":"integer","picture?":"string","faces?":"[integer]","whole?":"bool","corners?":"[[integer,integer]]","op":"move|turn|size|mirror|straighten|flat|own|pack|even|cut|join|pin|ahead|sides|round|picture|wear|match","bitmap?":"string (bitm)","by?":"number or [number,number]","smaller?":"bool","paint?":"bool","room?":"integer"}"#,
    r#"{"faces":"[integer]","said":"[string]"}"#,
    r#"{"tag":"bipd:invented\\stickman","faces":[0],"op":"flat"}"#,
);

impl Provider for ModelWrap {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ, SET]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        match method {
            m::MODEL_WRAP_READ => Some(read(app, &P(params))),
            m::MODEL_WRAP_SET => Some(set(app, &P(params))),
            _ => None,
        }
    }
}

/// What is asked of a wrap, by its words.
fn op(p: &P, wearing: crate::app::model_view::bench::Wearing) -> Result<WrapOp, RpcError> {
    let invalid = |why: &str| err(code::INVALID_PARAMS, why);
    let name = p.str("op")?;
    let by = p.get("by");
    let two = || by.and_then(|v| serde_json::from_value::<[f32; 2]>(v.clone()).ok());
    let one = || by.and_then(Value::as_f64).map(|v| v as f32);
    let smaller = p.bool("smaller")?;
    if smaller && name != "pack" {
        return Err(invalid("smaller: goes with pack"));
    }
    Ok(match name {
        "pack" if smaller => WrapOp::PackSmall,
        "move" => WrapOp::Move(two().ok_or_else(|| invalid("by: two numbers, in pixels"))?),
        "turn" => WrapOp::Turn(one().ok_or_else(|| invalid("by: a number, in degrees"))?),
        "size" => WrapOp::Size(two().or_else(|| one().map(|v| [v; 2])).ok_or_else(|| invalid("by: how many times as large, one number or two"))?),
        "mirror" => WrapOp::Mirror,
        "straighten" => WrapOp::Straighten,
        "flat" => wearing.flat(),
        "own" => WrapOp::Own,
        "pack" => WrapOp::Pack,
        "even" => {
            let sharp = one().unwrap_or(1.0);
            if !(0.1..=4.0).contains(&sharp) {
                return Err(invalid("by: how sharp beside the usual, 0.1 to 4"));
            }
            WrapOp::Even(sharp)
        }
        "cut" => WrapOp::Cut,
        "join" => WrapOp::Join,
        "pin" => WrapOp::Pin,
        "ahead" => WrapOp::Lay(Seen::Ahead),
        "sides" => WrapOp::Lay(Seen::Sides),
        "round" => WrapOp::Lay(Seen::Round),
        _ => return Err(invalid("op: move, turn, size, mirror, straighten, flat, own, pack, even, cut, join, pin, ahead, sides, round, picture, wear or match")),
    })
}

/// What becomes of the paint.
fn paint(p: &P) -> Result<Paint, RpcError> {
    let invalid = |why: String| err(code::INVALID_PARAMS, why);
    let along = match p.get("paint") {
        None => true,
        Some(v) => v.as_bool().ok_or_else(|| invalid("paint: true or false".into()))?,
    };
    let usual = Paint::default();
    match (along, p.opt_u64("room")?) {
        (false, None) => Ok(Paint::Stays),
        (false, Some(_)) => Err(invalid("room: goes with the paint, which stays".into())),
        (true, None) => Ok(usual),
        (true, Some(n)) if n <= u64::from(MOST_ROOM) => Ok(Paint::Along { room: n as u32 }),
        (true, Some(_)) => Err(invalid(format!("room: 0 to {MOST_ROOM} pixels"))),
    }
}

/// Gives one of the materials pictures of its own.
fn own_picture(app: &mut App, p: &P) -> Reply {
    if let Some(name) = ["faces", "whole", "corners", "by", "smaller", "paint", "room"].into_iter().find(|name| p.get(name).is_some()) {
        return Err(err(code::INVALID_PARAMS, format!("{name}: picture is about the whole material")));
    }
    let Of { mode, materials, laid, .. } = one_of(app, p)?;
    let made = laid.and_then(|laid| materials.iter().find(|m| m.material == laid.material));
    let made = made.ok_or_else(|| err(code::REFUSED, "nothing it shows has a material"))?;
    let graph = app.worn_graph().map_err(|why| err(code::REFUSED, why))?;
    let tag = resolve(app, p)?;
    let two = app.other_model(tag);
    let many = app.own_pictures(&graph, mode, two, made).map_err(|why| err(code::REFUSED, why))?;
    Ok(json!({ "faces": [], "said": [format!("It has {} of its own", plural(many, "picture", "pictures"))] }))
}

/// Has one of the materials show another bitmap.
fn wear(app: &mut App, p: &P) -> Reply {
    if let Some(name) = ["faces", "whole", "corners", "by", "smaller", "paint", "room"].into_iter().find(|name| p.get(name).is_some()) {
        return Err(err(code::INVALID_PARAMS, format!("{name}: wear is about the whole material")));
    }
    let want = json!(p.str("bitmap")?);
    let bitmap = lookup(app.shown_tags(), &want).map_err(|e| err(code::INVALID_PARAMS, format!("bitmap: {e}")))?;
    let Of { materials, laid, picture, .. } = one_of(app, p)?;
    let made = laid.and_then(|laid| materials.iter().find(|m| m.material == laid.material));
    let sheet = made.and_then(|m| Some((m, m.sheets.iter().find(|s| Some(&s.name) == picture.as_ref())?)));
    let (made, sheet) = sheet.ok_or_else(|| err(code::REFUSED, "the material wears no picture there"))?;
    app.wear_picture(made, sheet, bitmap).map_err(|why| err(code::REFUSED, why))?;
    Ok(json!({ "faces": [], "said": ["All with the material wear it"] }))
}

/// Lays the other model of a weapon as the one that shows is laid.
fn match_other(app: &mut App, p: &P) -> Reply {
    if let Some(name) = ["material", "picture", "faces", "whole", "corners", "by", "smaller", "paint", "room"].into_iter().find(|name| p.get(name).is_some()) {
        return Err(err(code::INVALID_PARAMS, format!("{name}: match is about the whole model")));
    }
    let tag = resolve(app, p)?;
    let said = app.wrap_match(tag).map_err(|why| err(code::REFUSED, why))?;
    Ok(json!({ "faces": [], "said": said }))
}

/// What there is to say of the two models of a weapon, or null.
fn two(app: &mut App, tag: map::TagId) -> Value {
    let Ok(target) = app.model_setup(tag).map(|s| s.target) else { return Value::Null };
    let (Some(two), Some(other)) = (app.wrap_two(&target), target.other) else { return Value::Null };
    json!({ "shows": if two.hands { "hands" } else { "held" }, "other": tag_ref(app.shown_tags(), other), "same_picture": two.same.as_ref().ok(), "picture_off": two.same.as_ref().err(), "other_faces": two.faces.as_ref().ok(), "faces_off": two.faces.as_ref().err(), "match_off": two.off })
}

fn set(app: &mut App, p: &P) -> Reply {
    match p.str("op")? {
        "picture" => return own_picture(app, p),
        "match" => return match_other(app, p),
        "wear" => return wear(app, p),
        _ => {}
    }
    let (op, paint) = (op(p, app.model_view.wearing)?, paint(p)?);
    let (tag, of) = (resolve(app, p)?, one_of(app, p)?);
    let Some(laid) = of.laid else { return Err(err(code::REFUSED, "nothing it shows has a material")) };
    if let Some(v) = p.get("corners") {
        let corners: Vec<(u32, u8)> = serde_json::from_value(v.clone()).map_err(|_| err(code::INVALID_PARAMS, "corners: a list of [face, corner]"))?;
        if p.get("faces").is_some() || p.get("whole").is_some() {
            return Err(err(code::INVALID_PARAMS, "corners: go without faces and whole"));
        }
        let points = points(&laid, &corners).map_err(|why| err(code::INVALID_PARAMS, why))?;
        if matches!(op, WrapOp::Cut | WrapOp::Join) {
            let sides = corners.iter().filter_map(|(face, k)| laid.points().side_of(*face, [*k, (*k + 1) % 3])).collect();
            let done = if op == WrapOp::Cut { app.wrap_cut(tag, &laid, &sides) } else { app.wrap_join(tag, &laid, &sides, paint) };
            let Done { names, said } = done.map_err(|why| err(code::REFUSED, why))?;
            return Ok(json!({ "faces": app.wrap_drawn(tag, &names), "said": said }));
        }
        if op == WrapOp::Pin {
            let Done { names, said } = app.wrap_pin(tag, &laid, &points).map_err(|why| err(code::REFUSED, why))?;
            return Ok(json!({ "faces": app.wrap_drawn(tag, &names), "said": said }));
        }
        let map = laid.loose(&points).and_then(|l| op.map(l.ends)).ok_or_else(|| err(code::INVALID_PARAMS, "op: corners take move, turn or size"))?;
        let points: Vec<u32> = points.into_iter().collect();
        let Done { names, said } = app.wrap_points(tag, &laid, &points, map, paint).map_err(|why| err(code::REFUSED, why))?;
        return Ok(json!({ "faces": app.wrap_drawn(tag, &names), "said": said }));
    }
    if matches!(op, WrapOp::Cut | WrapOp::Join | WrapOp::Pin) {
        return Err(err(code::INVALID_PARAMS, "corners: pin takes some, and cut and join the sides that start from them"));
    }
    let mut faces: Vec<u32> = match p.get("faces") {
        None => Vec::new(),
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| err(code::INVALID_PARAMS, "faces: a list of whole numbers"))?,
    };
    if let Some(n) = faces.iter().find(|n| !laid.has(**n)) {
        return Err(err(code::INVALID_PARAMS, format!("faces: face {n} is not of the material shown: model.wrap.read with at says which faces lie there")));
    }
    if p.bool("whole")? {
        let pieces: BTreeSet<u32> = faces.iter().filter_map(|n| laid.piece_of(*n)).collect();
        faces = pieces.into_iter().flat_map(|n| laid.faces_in(n)).collect();
    }
    if op == WrapOp::Pack {
        let fits = app.pack_widths(tag, &laid).map_err(|why| err(code::REFUSED, why))?;
        if fits.shrinks() {
            return Err(err(code::REFUSED, format!("{}. smaller: true packs them all the same", fits.words())));
        }
    }
    let done = match op {
        WrapOp::Lay(seen) => app.wrap_seen(tag, &laid, &faces, seen, paint),
        _ => app.wrap_edit(tag, &laid, &faces, op, paint),
    };
    let Done { names, said } = done.map_err(|why| err(code::REFUSED, why))?;
    Ok(json!({ "faces": app.wrap_drawn(tag, &names), "said": said }))
}

/// The points that `corners` of faces are.
fn points(laid: &Laid, corners: &[(u32, u8)]) -> Result<BTreeSet<u32>, String> {
    if corners.is_empty() {
        return Err("corners: name one at least".to_owned());
    }
    let point = |(face, corner): &(u32, u8)| {
        let of = laid.points().of(*face).ok_or_else(|| format!("corners: face {face} is not of the material shown: model.wrap.read with at says which faces lie there"))?;
        of.get(usize::from(*corner)).copied().ok_or_else(|| format!("corners: {corner} is not 0, 1 or 2"))
    };
    corners.iter().map(point).collect()
}

#[cfg(test)]
#[test]
fn corners_name_points_once() {
    let laid = Laid::new(&crate::app::model_view::laid::tests::piece(), 0, Default::default(), [64, 32]);
    let all: Vec<(u32, u8)> = [0, 1].into_iter().flat_map(|f| [(f, 0), (f, 1), (f, 2)]).collect();
    assert_eq!(points(&laid, &all).unwrap().len(), 4, "two of a square's faces share two");
    assert!(points(&laid, &[(9, 0)]).is_err() && points(&laid, &[(0, 3)]).is_err() && points(&laid, &[]).is_err());
}

/// What a call is about: one picture of one material, and how it lies.
struct Of {
    mode: map::TagId,
    materials: Vec<Made>,
    picture: Option<String>,
    size: [u32; 2],
    laid: Option<Laid>,
}

fn one_of(app: &mut App, p: &P) -> Result<Of, RpcError> {
    let invalid = |why: String| err(code::INVALID_PARAMS, why);
    let tag = resolve(app, p)?;
    let (wanted, named) = (p.opt_u64("material")?, p.opt_str("picture")?);
    let piece = app.model_view_pose(tag).map_err(|e| err(code::REFUSED, e))?.piece;
    let (mode, materials) = (piece.mode, app.model_materials(&piece));
    let one = match wanted {
        Some(n) => Some(materials.iter().find(|m| u64::from(m.material) == n).ok_or_else(|| invalid(format!("material: nothing it shows is made of {n}")))?),
        None => materials.iter().find(|m| !m.sheets.is_empty()).or(materials.first()),
    };
    let Some(one) = one else { return Ok(Of { mode, materials, picture: None, size: BLANK, laid: None }) };
    let sheet = match named {
        Some(n) => Some(one.sheets.iter().find(|s| s.name.eq_ignore_ascii_case(n)).ok_or_else(|| invalid(format!("picture: the material has no {n:?}")))?),
        None => one.sheets.first(),
    };
    let size = sheet.and_then(|s| app.worn_picture(s.bitmap, s.image).ok()).map_or(BLANK, |p| [p.width.max(1), p.height.max(1)]);
    let [cuts, pins] = app.wrap_cuts(tag, &piece);
    let there = others(&piece, &materials, one.material);
    let laid = Laid::cut(&piece, one.material, sheet.and_then(|s| s.tile).unwrap_or_default(), size, cuts).with_pins(pins).with_others(there);
    let picture = sheet.map(|s| s.name.clone());
    Ok(Of { mode, materials, picture, size, laid: Some(laid) })
}

fn read(app: &mut App, p: &P) -> Reply {
    let invalid = |why: String| err(code::INVALID_PARAMS, why);
    let at = match p.get("at") {
        None => None,
        Some(v) => Some(serde_json::from_value::<[f32; 2]>(v.clone()).map_err(|_| invalid("at: two numbers from 0 to 1".into()))?),
    };
    let Of { mode, materials: all, picture: named, size, laid } = one_of(app, p)?;
    let picture = |s: &Sheet| {
        json!({ "name": s.name, "bitmap": tag_ref(app.shown_tags(), s.bitmap), "image": s.image, "repeats": s.tile.map(|t| t.times), "starts": s.tile.map(|t| t.from) })
    };
    let made = |m: &Made| json!({ "material": m.material, "shader": m.shader, "pictures": m.sheets.iter().map(picture).collect::<Vec<_>>() });
    let materials: Vec<Value> = all.iter().map(made).collect();

    let tag = resolve(app, p)?;
    let two = two(app, tag);
    let Some(laid) = laid else { return Ok(json!({ "materials": materials, "lies": null, "two": two })) };
    let mut lies = json!({ "material": laid.material, "picture": named, "size": size, "faces": laid.faces(), "pieces": laid.pieces(), "stretch": laid.spread });
    let found = laid.survey();
    let over: Vec<Value> = found.over.iter().map(|(piece, pixels)| json!({ "faces": laid.faces_in(*piece), "pixels": pixels })).collect();
    lies["check"] = json!({ "far": found.far, "nowhere": found.nowhere, "over": over, "around": found.outside, "places": found.places });
    if let Some(at) = at {
        lies["at"] = json!(laid.all_at(at, MOST));
    }
    if let Some(v) = p.get("corners") {
        let faces: Vec<u32> = serde_json::from_value(v.clone()).map_err(|_| invalid("corners: a list of whole numbers".into()))?;
        let all = laid.points();
        let of = |n: &u32| all.of(*n).map(|of| of.map(|p| all.at[p as usize])).ok_or_else(|| invalid(format!("corners: face {n} is not of the material shown: model.wrap.read with at says which faces lie there")));
        lies["corners"] = json!(faces.iter().map(of).collect::<Result<Vec<_>, _>>()?);
    }
    let mut out = json!({ "materials": materials, "lies": lies, "two": two });
    if p.bool("worn")?
        && let Some(made) = all.iter().find(|m| m.material == laid.material)
    {
        let graph = app.worn_graph().map_err(|why| err(code::REFUSED, why))?;
        let also = app.also_worn(&graph, mode, made);
        let two = app.other_model(tag);
        out["worn"] = json!({ "models": also.models, "level": also.level, "own_off": app.own_pictures_off(&graph, mode, two, made) });
    }
    Ok(out)
}
