//! An invented take for My face: a drawn face says two seconds of nothing in
//! particular. Nobody was filmed, and no camera or microphone is opened.

use serde_json::{Value, json};
use studio_proto::code;

use crate::App;
use crate::api::{MethodDef, Reply, def, err};
use crate::app::faces::{Act, Step};

pub(super) const METHOD: MethodDef = def(
    "tour.face",
    "Put an invented take on My face for the line in front (lips.view {tag} puts one there), as a stand-in for its drawings, and show the part of the page given. Requires isolated serve. The face counts in, talks for two seconds, turns away once and blinks. face.view's reading is true until the take is read.",
    r#"{"step?":"set_up|record|clean_up|put_in (default clean_up)"}"#,
    r#"{"take":"integer","ticks":"integer"}"#,
    r#"{}"#,
);

const SECONDS: f64 = 2.0;

pub(super) fn open(app: &mut App, params: &Value) -> Reply {
    let step = match params.as_object() {
        Some(p) if p.keys().all(|k| k == "step") => p.get("step").cloned(),
        _ => return Err(err(code::INVALID_PARAMS, "tour.face takes step alone")),
    };
    let step = step.map(serde_json::from_value).transpose().map_err(|e: serde_json::Error| err(code::INVALID_PARAMS, e.to_string()))?.unwrap_or(Step::CleanUp);
    let refused = |why: String| err(code::REFUSED, why);
    let before = app.faces.takes().count();
    app.faces_act_out(SECONDS).map_err(refused)?;
    if app.faces.takes().count() == before {
        let why = app.faces.said.clone().and_then(Result::err).unwrap_or_else(|| "The invented take was not kept".to_owned());
        return Err(refused(why));
    }
    app.faces_act(&Act::Step { step }).map_err(refused)?;
    let taken = app.faces.takes().last().ok_or_else(|| refused("The invented take was not kept".to_owned()))?;
    Ok(json!({"take": taken.id, "ticks": taken.ticks()}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell_tests::Temp;
    use crate::app::tag_tests;

    #[test]
    fn a_line_in_front_gets_a_take_and_no_line_is_refused() {
        let t = Temp::new("tour-face");
        let (mut app, ..) = tag_tests::app_with_registry(&t.0, crate::api::sound::tests::mouth_map(), tag_tests::registry());
        app.audition.headless = true;
        assert_eq!(open(&mut app, &json!({})).unwrap_err().code, code::REFUSED);
        assert_eq!(app.faces.takes().count(), 0);

        let line = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"snd!").expect("the invented sound").id;
        app.lips_follow(line);
        let first = open(&mut app, &json!({})).unwrap();
        assert_eq!((app.faces.step, app.faces.taken().map(|t| t.id)), (Step::CleanUp, Some(1)));
        assert!(first["ticks"].as_u64().is_some_and(|n| n >= 60), "two seconds: {first}");
        assert!(!app.faces.looking(), "no camera was opened");
        assert_eq!(open(&mut app, &json!({"step": "record"})).unwrap()["take"], 2);
        assert_eq!(app.faces.step, Step::Record);
    }
}
