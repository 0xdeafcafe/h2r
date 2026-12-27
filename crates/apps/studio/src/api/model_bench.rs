//! `model.view`: which bench the Model page is on, and how the way a picture
//! lies is looked at there (`app/model_view/bench.rs`;
//! docs/apps/studio/design/model.md).
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::tag_fields::resolve;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::edit_lines::tag_ref;
use crate::app::model_view::bench::{Bench, Wearing};
use crate::app::model_view::bright;
use crate::app::{Action, NavAction};

/// The provider.
#[derive(Default)]
pub struct ModelBench;

const VIEW: MethodDef = def(
    m::MODEL_VIEW,
    "What the Model page is set up for, and how the way a picture lies on the model is looked at there. bench is the page's tab: looks, damage, shape, wrap or bumps (benches lists the model's; a render model by itself has looks, shape and wrap). wrap is what the model wears where the way its picture lies is looked at: picture, squares in its place, or stretch, each face coloured by how far it pulls the picture; said with no bench it brings the wrap bench. brighter, 1 to 4, is how much brighter the flat picture is shown (null, which it starts as, goes by the picture); it is never saved. shows is which of a weapon's two models the wrap bench is about: hands, the one in the player's hands, or held, the one everyone else sees; said with no bench it brings the wrap bench, and it is null for a thing with one model. tag comes to the front as shell.open brings it. With nothing but tag it changes nothing else. model.setup.set has the look worn, tag.view the camera",
    r#"{"tag":"string (hlmt, mode, vehi, bipd, weap or another object)","bench?":"looks|damage|shape|wrap|bumps","wrap?":"picture|squares|stretch","brighter?":"number|null","shows?":"hands|held"}"#,
    r#"{"tag":"string","bench":"string","benches":"[string]","wrap":"picture|squares|stretch","brighter":"number|null","shows":"hands|held|null"}"#,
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

fn view(app: &mut App, p: &P) -> Reply {
    let invalid = |why: String| err(code::INVALID_PARAMS, why);
    let tag = resolve(app, p)?;
    let bench = p.opt_str("bench")?.map(|id| Bench::parse(id).ok_or_else(|| invalid(format!("bench: looks, damage, shape, wrap or bumps, not {id}")))).transpose()?;
    let wrap = p.opt_str("wrap")?.map(|id| Wearing::parse(id).ok_or_else(|| invalid(format!("wrap: picture, squares or stretch, not {id}")))).transpose()?;
    let shows = match p.opt_str("shows")? {
        None => None,
        Some("hands") => Some(true),
        Some("held") => Some(false),
        Some(other) => return Err(invalid(format!("shows: hands or held, not {other}"))),
    };
    let bench = bench.or((wrap.is_some() || shows.is_some()).then_some(Bench::Wrap));
    // Null says to go by the picture, and nothing said leaves it.
    let brighter = match p.0.get("brighter") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => match v.as_f64().map(|n| n as f32).filter(|n| (1.0..=bright::MOST).contains(n)) {
            Some(n) => Some(Some(n)),
            None => return Err(invalid(format!("brighter: 1 to {}, or null, not {v}", bright::MOST))),
        },
    };
    let target = app.model_setup(tag).map_err(|e| err(code::REFUSED, e))?.target;
    let benches = Bench::of(target.alone());
    if shows.is_some() && target.other.is_none() {
        return Err(err(code::REFUSED, "it has one model alone"));
    }
    if let Some(bench) = bench.filter(|b| !benches.contains(b)) {
        return Err(err(code::REFUSED, format!("a render model by itself has no {}", bench.id())));
    }
    if app.front_tag_doc() != Some(tag) {
        app.dispatch(Action::Navigate(NavAction::Go { tag, path: None, element: None }));
    }
    let state = app.model_view.state_for(tag);
    if let Some(bench) = bench {
        state.set_bench(bench);
    }
    if let Some(hands) = shows {
        state.show_hands(hands);
    }
    let on = state.bench();
    let shows = target.other.map(|_| if state.in_hands() { "hands" } else { "held" });
    let wearing = &mut app.model_view.wearing;
    wearing.look = wrap.unwrap_or(wearing.look);
    wearing.bright = brighter.unwrap_or(wearing.bright);
    let (wrap, brighter) = (wearing.look_id(), wearing.bright);
    Ok(json!({ "tag": tag_ref(app.shown_tags(), tag), "bench": on.id(), "benches": benches.iter().map(|b| b.id()).collect::<Vec<_>>(), "wrap": wrap, "brighter": brighter, "shows": shows }))
}
