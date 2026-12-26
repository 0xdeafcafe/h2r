//! `model.damage.*`: what damage does to a model, in one answer; edits of
//! it by part and state; and a hit on the model in the picture
//! (`app/model_damage.rs`; docs/apps/studio/model-tab.md, "Damage").
use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::model_damage::{self, edit::Edit, hit::Blow, plan::Plan};
use crate::app::tag_api;

/// The provider.
#[derive(Default)]
pub struct ModelDamage;

const READ: MethodDef = def(
    m::MODEL_DAMAGE_READ,
    "What damage does to an object's model. parts is the table: the whole (part null) and each part, its share of the health, its versions, and for new, minor, medium, major and destroyed the version the look shows and the steps that bring it. warnings are what the table marks, each with the edits for model.damage.set that put it right. sections is the same as the tag has it: each damage section with its share of the health and its responses in order (`left` is what is left of the section when it runs, 1 to 0; `damage` the points that takes; `does` what happens), and variant a variant's looks: each region's choices with their share of the draws and the permutation of each damage state. `words` is one line a response. Unsaved edits included; every part has its tag.set path",
    r#"{"tag":"string (hlmt, bipd, vehi, weap or another object)","variant?":"integer (default: the one shown in the Model tab)"}"#,
    r#"{"tag":"string","hlmt":"string","parts":"[{part,section,share,points,versions,states:{new|minor|medium|major|destroyed:{shows,keeps_playing,steps:[{section,path,left,when,does}]}}}]","warnings":"[{part,states,words,fix:{name,edits}|null}]","health":"{path,maximum,stun_damage,stun_time,recharge_time,recharge_to,flags}|null","shields":"{path,maximum,stun_damage,stun_time,recharge_time,damaged_below,damaged_effect,depleted_effect,recharging_effect}|null","sections":"[{index,name,path,share,vitality,flags,stun_time,recharge_time,materials,responses:[{index,path,left,damage,needs,region,state,does,delay,skip,words}]}]","variant":"{index,name,path,regions:[{region,path,choices:[{permutation,path,probability,share,states:[{state,permutation,effect,marker,when,path}]}]}],objects:[{marker,object,path}]}|null","words":"[string]","notes":"[string]"}"#,
    r#"{"tag":"bipd:invented\\stickman"}"#,
);

const SET: MethodDef = def(
    m::MODEL_DAMAGE_SET,
    "Edit what damage does to a model by part and state, as one undo step: every edit or none. Each edit has do. step {part, state: minor|medium|major|destroyed, left? (0 to 1 of the part's health), shows? (the version; null draws nothing), plays?, at?, keeps_playing?, keeps_at?, hurts? (a jpt!), hurts_at?, waits? (seconds), waits_plays?, waits_at?, skip? (0 to 1), needs? (one hit of more than this share), hit_by? (receives_all_damage|receives_area_effect_damage|receives_local_damage), throws_out? (a seat), breaks? (destroy_one_of_group|destroy_entire_group|loosen_one_of_group|loosen_entire_group), breaks_group?, breaks_off? (a point), kills?, flags?, section? (a name, or whole for a step that comes when all the health is gone)} makes the step, the part's section and the health it needs, and picks the version named for the state; with no part it is the whole's, and state new with shows is the part's own version. remove {part?, state, section?}. part {part, share? or points?, mends_after?, all_back_in?, hit_by? (materials)}. whole {health?, shield?, mends_after?, all_back_in?}. order {part} puts its steps in order. even shares the health out evenly. fill {part?} makes a step for every version called minor, medium, major or destroyed. seat {seat, takes}. Versions go in the look shown, in variant, or with every_look in all. A name given as null is emptied",
    r#"{"tag":"string (hlmt, bipd, vehi, weap or another object)","edits":"[{do,...}]","variant?":"integer (default: the one shown)","every_look?":"boolean (default false)"}"#,
    r#"{"tag":"string","hlmt":"string","done":"[string] (what each edit did)","parts":"[...] (as model.damage.read)","warnings":"[...]"}"#,
    r#"{"tag":"bipd:invented\\stickman","edits":[{"do":"whole","health":200},{"do":"step","part":"one","state":"destroyed","shows":"torso"}]}"#,
);

const HIT: MethodDef = def(
    m::MODEL_DAMAGE_HIT,
    "Hit the model in the picture and see what comes of it, by the game's own arithmetic; nothing is saved. One of: damage (points) or with (a jpt!, proj or weap tag), on a part, a section, or with neither on the model as a whole; mend (a part, or true for all of it); left (0 to 1), which wears all of it down evenly. One hit brings one step of a part, however hard it is. anim.sample draws it. Alone it says how hurt the model is",
    r#"{"tag":"string (hlmt, bipd, vehi, weap or another object)","part?":"string","section?":"string","damage?":"number","with?":"string","times?":"integer (1 to 100, default 1)","mend?":"string|true","left?":"number"}"#,
    r#"{"tag":"string","damage":"number|null (what one hit did)","whole":"{left,points,dead,destroyed}","parts":"[{part,state,shows,left,points}]","came":"[string] (what the last hit brought)"}"#,
    r#"{"tag":"bipd:invented\\stickman"}"#,
);

impl Provider for ModelDamage {
    fn methods(&self) -> Vec<MethodDef> {
        vec![READ, SET, HIT]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::MODEL_DAMAGE_READ => Some(read(app, &p)),
            m::MODEL_DAMAGE_SET => Some(set(app, &p)),
            m::MODEL_DAMAGE_HIT => Some(hit(app, &p)),
            _ => None,
        }
    }
}

fn refused(e: String) -> agent_proto::RpcError {
    err(code::REFUSED, e)
}

fn invalid(e: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, e)
}

/// The tag, its `hlmt` and the look asked for.
fn target(app: &mut App, p: &P) -> Result<(TagId, TagId, Option<usize>), agent_proto::RpcError> {
    let tag = resolve(app, p)?;
    let setup = app.model_setup(tag).map_err(refused)?;
    let hlmt = setup
        .target
        .hlmt
        .ok_or_else(|| refused("a render model alone takes no damage: name its hlmt or object".into()))?;
    let variant = p.opt_usize("variant")?;
    if let Some(v) = variant.filter(|&v| v >= setup.variants.len()) {
        return Err(invalid(format!("variant: the model has {}, no {v}", setup.variants.len())));
    }
    Ok((tag, hlmt, variant.or(setup.variant)))
}

fn name(app: &App, id: TagId) -> Value {
    json!(crate::app::edit_lines::tag_ref(app.shown_tags(), id))
}

/// Puts the table in an answer.
fn with_table(app: &App, hlmt: TagId, look: Option<usize>, out: &mut Value) -> Result<(), agent_proto::RpcError> {
    let plan = Plan::read(app.shown_tags(), hlmt, look).map_err(refused)?;
    let mut table = model_damage::table(&plan);
    out["parts"] = table["parts"].take();
    out["warnings"] = table["warnings"].take();
    Ok(())
}

fn read(app: &mut App, p: &P) -> Reply {
    let (tag, hlmt, look) = target(app, p)?;
    let mut out = model_damage::read(app.shown_tags(), hlmt, look).map_err(refused)?;
    with_table(app, hlmt, look, &mut out)?;
    out["tag"] = name(app, tag);
    out["hlmt"] = name(app, hlmt);
    Ok(out)
}

fn set(app: &mut App, p: &P) -> Reply {
    let (tag, hlmt, look) = target(app, p)?;
    let edits: Vec<Edit> = serde_json::from_value(p.get("edits").cloned().unwrap_or(Value::Null))
        .map_err(|e| invalid(format!("edits: {e}")))?;
    let every = p.bool("every_look")?;
    let done = app.model_damage_edit(tag, look, every, &edits).map_err(refused)?;
    let mut out = json!({ "tag": name(app, tag), "hlmt": name(app, hlmt), "done": done });
    with_table(app, hlmt, look, &mut out)?;
    Ok(out)
}

/// The points one hit does: given, or what a tag does.
fn damage(app: &App, p: &P) -> Result<f32, agent_proto::RpcError> {
    if p.get("with").is_none() {
        return p.opt_f32("damage")?.filter(|d| *d > 0.0).ok_or_else(|| invalid("damage: a number over 0"));
    }
    let doc = app.shown_tags();
    let with = tag_api::lookup(doc, &json!(p.str("with")?)).map_err(|e| invalid(format!("with: {e}")))?;
    model_damage::damage_of(doc, with).ok_or_else(|| refused(format!("{} does no damage by itself", name(app, with))))
}

/// The damage section a hit is on.
fn section(plan: &Plan, p: &P) -> Result<Option<usize>, agent_proto::RpcError> {
    match (p.opt_str("section")?, p.opt_str("part")?) {
        (Some(_), Some(_)) => Err(invalid("give part or section, not both")),
        (Some(s), None) => match plan.sections.iter().position(|x| x.name == s) {
            Some(i) => Ok(Some(i)),
            None => Err(invalid(format!("the model has no damage section {s:?}"))),
        },
        (None, Some(part)) => known(plan, part),
        (None, None) => Ok(None),
    }
}

/// `part` is one of the model's; its own section.
fn known(plan: &Plan, part: &str) -> Result<Option<usize>, agent_proto::RpcError> {
    plan.part(part).map(|q| q.section).ok_or_else(|| {
        let names: Vec<&str> = plan.parts.iter().map(|q| q.name.as_str()).collect();
        invalid(format!("the model has no part {part:?} (it has {})", names.join(", ")))
    })
}

fn hit(app: &mut App, p: &P) -> Reply {
    let (tag, ..) = target(app, p)?;
    let plan = app.model_damage_plan(tag).map_err(refused)?;
    let given: Vec<&str> = ["damage", "with", "mend", "left"].into_iter().filter(|k| p.get(k).is_some()).collect();
    if given.len() > 1 {
        return Err(invalid(format!("give one of damage, with, mend and left, not {}", given.join(" and "))));
    }
    let mut did = None;
    match given.first().copied() {
        None => {}
        Some("left") => {
            let left = p.opt_f32("left")?.filter(|l| (0.0..=1.0).contains(l)).ok_or_else(|| invalid("left: 0 to 1"))?;
            app.model_blow(tag, Blow::Left(left), 1).map_err(refused)?;
        }
        Some("mend") => match p.get("mend") {
            Some(Value::Bool(true)) => app.model_mend(tag),
            Some(Value::String(part)) => {
                known(&plan, part)?;
                app.model_blow(tag, Blow::Mend { part: part.clone() }, 1).map_err(refused)?;
            }
            _ => return Err(invalid("mend: a part's name, or true")),
        },
        Some(_) => {
            let damage = damage(app, p)?;
            let section = section(&plan, p)?;
            let times = p.opt_usize("times")?.unwrap_or(1);
            if !(1..=100).contains(&times) {
                return Err(invalid("times: 1 to 100"));
            }
            app.model_blow(tag, Blow::Hit { section, damage }, times).map_err(refused)?;
            did = Some(damage);
        }
    }
    let (plan, hurt) = app.model_hurt(tag).map_err(refused)?;
    let mut out = model_damage::hurt_json(&plan, &hurt);
    out["tag"] = name(app, tag);
    out["damage"] = json!(did);
    Ok(out)
}
