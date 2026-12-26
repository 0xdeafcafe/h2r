//! `model.damage.read`: what damage does to a model, in one answer
//! (`app/model_damage.rs`; docs/apps/studio/model-tab.md, "Damage").
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::model_damage;

/// The provider.
#[derive(Default)]
pub struct ModelDamage;

const READ: MethodDef = def(
    m::MODEL_DAMAGE_READ,
    "What damage does to an object's model: health, shields, each damage section with its share of the health and its responses in order (`left` is what is left of the section when it runs, 1 to 0; `damage` the points that takes; `does` what happens), and a variant's looks: each region's choices with their share of the draws and the permutation of each damage state. `words` is one line a response. Unsaved edits included; every part has its tag.set path",
    r#"{"tag":"string (hlmt, bipd, vehi, weap or another object)","variant?":"integer (default: the one shown in the Model tab)"}"#,
    r#"{"tag":"string","hlmt":"string","health":"{path,maximum,stun_damage,stun_time,recharge_time,recharge_to,flags}|null","shields":"{path,maximum,stun_damage,stun_time,recharge_time,damaged_below,damaged_effect,depleted_effect,recharging_effect}|null","sections":"[{index,name,path,share,vitality,flags,stun_time,recharge_time,materials,responses:[{index,path,left,damage,needs,region,state,does,delay,skip,words}]}]","variant":"{index,name,path,regions:[{region,path,choices:[{permutation,path,probability,share,states:[{state,permutation,effect,marker,when,path}]}]}],objects:[{marker,object,path}]}|null","words":"[string]","notes":"[string]"}"#,
    r#"{"tag":"bipd:invented\\stickman"}"#,
);

impl Provider for ModelDamage {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        (method == m::MODEL_DAMAGE_READ).then(|| read(app, &P(params)))
    }
}

fn read(app: &mut App, p: &P) -> Reply {
    let tag = resolve(app, p)?;
    let refused = |e: String| err(code::REFUSED, e);
    let setup = app.model_setup(tag).map_err(refused)?;
    let hlmt = setup
        .target
        .hlmt
        .ok_or_else(|| refused("a render model alone takes no damage: name its hlmt or object".into()))?;
    let variant = p.opt_usize("variant")?;
    if let Some(v) = variant.filter(|&v| v >= setup.variants.len()) {
        return Err(err(code::INVALID_PARAMS, format!("variant: the model has {}, no {v}", setup.variants.len())));
    }
    let doc = app.shown_tags();
    let name = |id| crate::app::edit_lines::tag_ref(doc, id);
    let mut out = model_damage::read(doc, hlmt, variant.or(setup.variant)).map_err(refused)?;
    out["tag"] = json!(name(tag));
    out["hlmt"] = json!(name(hlmt));
    Ok(out)
}
