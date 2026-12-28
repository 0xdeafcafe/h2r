//! `model.view`: which bench the Model page is on, and how the way a picture
//! lies is looked at there (`app/model_view/bench.rs`;
//! docs/apps/studio/design/model.md).
use map::TagId;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::edit_lines::tag_ref;
use crate::app::model_damage::plan::State;
use crate::app::model_view::{PartSelection, ShapeTool};
use crate::app::model_view::bench::{Bench, Wearing};
use crate::app::model_view::bright;

/// The provider.
#[derive(Default)]
pub struct ModelBench;

const VIEW: MethodDef = def(
    m::MODEL_VIEW,
    "What the Model page is set up for, and how the way a picture lies on the model is looked at there. bench is the page's tab: looks, damage, shape, wrap or bumps (benches lists the model's; a render model by itself has looks, shape and wrap). wrap is what the model wears where the way its picture lies is looked at: picture, squares in its place, or stretch, each face coloured by how far it pulls the picture; said with no bench it brings the wrap bench. each is how many dots wide one square is, 8, 16, 32 or 64. bends (1 to 180 degrees) and gap (0 to 40 dots) set what Lay flat uses. brighter, 1 to 4, is how much brighter the flat picture is shown (null, which it starts as, goes by the picture); it is never saved. shows is which of a weapon's two models the wrap bench is about: hands, the one in the player's hands, or held, the one everyone else sees; said with no bench it brings the wrap bench, and it is null for a thing with one model. selection picks a part by name and optionally a damage table cell; a null part picks the whole. piece picks a piece on the wrap bench by its number there, from 1, of the material that shows; said with no bench it brings the wrap bench, and a number past the last is said on the page. shape_tool picks the Shape picture tool without changing the mesh. tag comes to the front as shell.open brings it. With nothing but tag it changes nothing else. A thing with nothing to draw yet has no benches: the page has the ways to start its model, and the answer is blank. model.setup.set has the look worn, tag.view the camera",
    r#"{"tag":"string (hlmt, mode, vehi, bipd, weap or another object)","bench?":"looks|damage|shape|wrap|bumps","wrap?":"picture|squares|stretch","each?":"8|16|32|64","bends?":"number (degrees)","gap?":"number (dots)","brighter?":"number|null","shows?":"hands|held","piece?":"integer (from 1)","selection?":{"part?":"string|null","damage_step?":"new|minor|medium|major|destroyed"},"shape_tool?":"select|move|turn|size|raise|flatten|smooth|measure|take"}"#,
    r#"{"tag":"string","bench?":"string","benches":"[string]","wrap?":"picture|squares|stretch","each":"number","bends":"number","gap":"number","brighter":"number|null","shows":"hands|held|null","blank?":"true"}"#,
    r#"{"tag":"bipd:invented\\stickman","bench":"wrap","wrap":"squares"}"#,
);

impl Provider for ModelBench {
    fn methods(&self) -> Vec<MethodDef> {
        vec![VIEW]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        (method == m::MODEL_VIEW).then(|| view(app, &P(params)))
    }
}

/// Puts the Model page of `tag` in front.
fn bring(app: &mut App, tag: TagId) {
    if app.front_tag_doc() != Some(tag) {
        app.dispatch(app.brings(tag));
    }
    if app.front_tag_doc() == Some(tag) {
        app.show_model_tab(tag);
    }
}

fn view(app: &mut App, p: &P) -> Reply {
    let invalid = |why: String| err(code::INVALID_PARAMS, why);
    let tag = resolve(app, p)?;
    let bench = p.opt_str("bench")?.map(|id| Bench::parse(id).ok_or_else(|| invalid(format!("bench: looks, damage, shape, wrap or bumps, not {id}")))).transpose()?;
    let wrap = p.opt_str("wrap")?.map(|id| Wearing::parse(id).ok_or_else(|| invalid(format!("wrap: picture, squares or stretch, not {id}")))).transpose()?;
    let mut wearing = app.model_view.wearing;
    if let Some(each) = p.opt_u64("each")? {
        let each = u32::try_from(each).map_err(|why| invalid(format!("each: {why}")))?;
        wearing.set_each(each).map_err(|why| invalid(why.to_owned()))?;
    }
    if let Some(bends) = p.opt_f32("bends")? {
        wearing.set_bends(bends).map_err(|why| invalid(why.to_owned()))?;
    }
    if let Some(gap) = p.opt_f32("gap")? {
        wearing.set_gap(gap).map_err(|why| invalid(why.to_owned()))?;
    }
    let shows = match p.opt_str("shows")? {
        None => None,
        Some("hands") => Some(true),
        Some("held") => Some(false),
        Some(other) => return Err(invalid(format!("shows: hands or held, not {other}"))),
    };
    let piece = p.opt_u64("piece")?.map(|n| usize::try_from(n).ok().filter(|n| *n > 0).ok_or_else(|| invalid("piece: a number from 1".to_owned()))).transpose()?;
    let selection: Option<PartSelection> = p.get("selection").map(|v| serde_json::from_value(v.clone()))
        .transpose().map_err(|why| invalid(format!("selection: {why}")))?;
    let tool: Option<ShapeTool> = p.get("shape_tool").map(|v| serde_json::from_value(v.clone()))
        .transpose().map_err(|why| invalid(format!("shape_tool: {why}")))?;
    let damage_step = selection.as_ref().and_then(|s| s.damage_step);
    let bench = bench
        .or(tool.map(|_| Bench::Shape))
        .or(damage_step.map(|_| Bench::Damage))
        .or((wrap.is_some() || shows.is_some() || piece.is_some() || ["each", "bends", "gap"].iter().any(|key| p.get(key).is_some())).then_some(Bench::Wrap));
    // Null says to go by the picture, and nothing said leaves it.
    let brighter = match p.0.get("brighter") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => match v.as_f64().map(|n| n as f32).filter(|n| (1.0..=bright::MOST).contains(n)) {
            Some(n) => Some(Some(n)),
            None => return Err(invalid(format!("brighter: 1 to {}, or null, not {v}", bright::MOST))),
        },
    };
    if piece.is_some() && bench != Some(Bench::Wrap) {
        return Err(invalid("piece: requires the wrap bench".to_owned()));
    }
    if app.nothing_to_draw(tag) {
        if bench.is_some() || selection.is_some() {
            return Err(err(code::REFUSED, "there is nothing to draw yet: model.start or model.file.take gives it a shape"));
        }
        bring(app, tag);
        return Ok(json!({ "tag": tag_ref(app.shown_tags(), tag), "blank": true, "benches": [] }));
    }
    let setup = app.model_setup(tag).map_err(|e| err(code::REFUSED, e))?;
    let target = setup.target;
    let benches = Bench::of(target.alone());
    if shows.is_some() && target.other.is_none() {
        return Err(err(code::REFUSED, "it has one model alone"));
    }
    if let Some(bench) = bench.filter(|b| !benches.contains(b)) {
        return Err(err(code::REFUSED, format!("a render model by itself has no {}", bench.id())));
    }
    if let Some(selection) = &selection {
        let part = selection.part.as_deref();
        if let Some(part) = part
            && !setup.regions.iter().any(|r| r.name == part)
        {
            return Err(invalid(format!("selection: no model part named {part}")));
        }
        if let Some(step) = damage_step {
            if bench != Some(Bench::Damage) {
                return Err(invalid("selection: a damage step requires the damage bench".to_owned()));
            }
            let plan = app.model_damage_plan(tag).map_err(|e| err(code::REFUSED, e))?;
            if !plan.known || (step != State::New && plan.step(part, step).is_none()) {
                return Err(err(code::REFUSED, format!("no {} step for {}", step.words(), part.unwrap_or("the whole model"))));
            }
        }
    }
    if tool.is_some() && bench != Some(Bench::Shape) {
        return Err(invalid("shape_tool: requires the shape bench".to_owned()));
    }
    bring(app, tag);
    let state = app.model_view.state_for(tag);
    if let Some(bench) = bench {
        state.set_bench(bench);
    }
    if let Some(hands) = shows {
        state.show_hands(hands);
    }
    if selection.is_some() {
        state.selection_request = selection;
    }
    if tool.is_some() {
        state.shape_tool_request = tool;
    }
    if piece.is_some() {
        state.piece_request = piece;
    }
    let on = state.bench();
    let shows = target.other.map(|_| if state.in_hands() { "hands" } else { "held" });
    wearing.look = wrap.unwrap_or(wearing.look);
    wearing.bright = brighter.unwrap_or(wearing.bright);
    app.model_view.wearing = wearing;
    Ok(json!({ "tag": tag_ref(app.shown_tags(), tag), "bench": on.id(), "benches": benches.iter().map(|b| b.id()).collect::<Vec<_>>(), "wrap": wearing.look_id(), "each": wearing.each(), "bends": wearing.bends(), "gap": wearing.gap(), "brighter": wearing.bright, "shows": shows }))
}
