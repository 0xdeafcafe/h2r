//! `model.wrap.read`: how the pictures of a model's materials lie on it
//! (`app/model_view/laid.rs`; docs/apps/studio/design/model.md, "Wrap").
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::edit_lines::tag_ref;
use crate::app::model_view::laid::{Laid, Made, Sheet};

/// The provider.
#[derive(Default)]
pub struct ModelWrap;

/// The faces of a place that are listed.
const MOST: usize = 256;
/// A picture that does not read is a square of this many pixels.
const BLANK: [u32; 2] = [256; 2];

const READ: MethodDef = def(
    m::MODEL_WRAP_READ,
    "How a picture of one of a model's materials lies on what the picture of the model shows. materials lists each material that is drawn, by its element in the render model, with its shader and the pictures of it that lie on the faces: repeats is how often one goes across and down and starts where, both null while the shader doesn't say. A model's corners have one place on a picture each, so every picture of a material uses the same. lies is about one picture: material (default the first with one) and its picture by name (default the first): its size in pixels, the faces that show it, the pieces they hang together in, and stretch, how wide its pixels are where they are narrowest and widest beside the usual. check is what the Wrap bench says of it: far, the faces whose pixels are over twice as wide or as narrow as usual; nowhere, the faces with no room on the picture; over, the pieces a little past its edge and by how many pixels; around, the faces of pieces that go round the picture, which is no fault; and places, how many places the pieces lie on. at, a place on the picture from 0 to 1, adds the faces that lie there",
    r#"{"tag":"string (hlmt, mode, vehi, bipd, weap or another object)","material?":"integer","picture?":"string","at?":"[number,number]"}"#,
    r#"{"materials":"[{material,shader,pictures:[{name,bitmap,image,repeats:[x,y]|null,starts:[x,y]|null}]}]","lies":"{material,picture,size,faces,pieces,stretch:[least,most],check:{far:[integer],nowhere:[integer],over:[{faces:[integer],pixels}],around:[integer],places},at?:[integer]}|null"}"#,
    r#"{"tag":"bipd:invented\\stickman"}"#,
);

impl Provider for ModelWrap {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        (method == m::MODEL_WRAP_READ).then(|| read(app, &P(params)))
    }
}

fn read(app: &mut App, p: &P) -> Reply {
    let invalid = |why: String| err(code::INVALID_PARAMS, why);
    let tag = resolve(app, p)?;
    let (wanted, named) = (p.opt_u64("material")?, p.opt_str("picture")?);
    let at = match p.get("at") {
        None => None,
        Some(v) => Some(serde_json::from_value::<[f32; 2]>(v.clone()).map_err(|_| invalid("at: two numbers from 0 to 1".into()))?),
    };
    let piece = app.model_view_pose(tag).map_err(|e| err(code::REFUSED, e))?.piece;
    let all = app.model_materials(&piece);
    let picture = |s: &Sheet| {
        json!({ "name": s.name, "bitmap": tag_ref(app.shown_tags(), s.bitmap), "image": s.image, "repeats": s.tile.map(|t| t.times), "starts": s.tile.map(|t| t.from) })
    };
    let made = |m: &Made| json!({ "material": m.material, "shader": m.shader, "pictures": m.sheets.iter().map(picture).collect::<Vec<_>>() });
    let materials: Vec<Value> = all.iter().map(made).collect();

    let one = match wanted {
        Some(n) => Some(all.iter().find(|m| u64::from(m.material) == n).ok_or_else(|| invalid(format!("material: nothing it shows is made of {n}")))?),
        None => all.iter().find(|m| !m.sheets.is_empty()).or(all.first()),
    };
    let Some(one) = one else { return Ok(json!({ "materials": materials, "lies": null })) };
    let sheet = match named {
        Some(n) => Some(one.sheets.iter().find(|s| s.name.eq_ignore_ascii_case(n)).ok_or_else(|| invalid(format!("picture: the material has no {n:?}")))?),
        None => one.sheets.first(),
    };
    let size = sheet.and_then(|s| app.bitmap_picture(s.bitmap, s.image).ok()).map_or(BLANK, |p| [p.width.max(1), p.height.max(1)]);
    let laid = Laid::new(&piece, one.material, sheet.and_then(|s| s.tile).unwrap_or_default(), size);
    let mut lies = json!({ "material": one.material, "picture": sheet.map(|s| &s.name), "size": size, "faces": laid.faces(), "pieces": laid.pieces(), "stretch": laid.spread });
    let found = laid.survey();
    let over: Vec<Value> = found.over.iter().map(|(piece, pixels)| json!({ "faces": laid.faces_in(*piece), "pixels": pixels })).collect();
    lies["check"] = json!({ "far": found.far, "nowhere": found.nowhere, "over": over, "around": found.outside, "places": found.places });
    if let Some(at) = at {
        lies["at"] = json!(laid.all_at(at, MOST));
    }
    Ok(json!({ "materials": materials, "lies": lies }))
}
