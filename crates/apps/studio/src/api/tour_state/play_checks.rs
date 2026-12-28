//! Isolated Level checks with reports and no child game.

use serde_json::json;
use studio_proto::code;

use super::super::{MethodDef, P, Reply, def, err};
use crate::App;

pub(in crate::api) const METHOD: MethodDef = def(
    "tour.play_checks",
    "In --serve --isolated, install or clear a stand-in Level checks report. The controls read and change the stand-in without starting the game.",
    r#"{"on":"boolean"}"#,
    r#"{"stand_in":"boolean"}"#,
    r#"{"on":true}"#,
);

pub(in crate::api) fn set(app: &mut App, params: &P) -> Reply {
    let on = params.bool("on")?;
    app.play_check_stand_in(on).map_err(|why| err(code::REFUSED, why))?;
    Ok(json!({"stand_in": on}))
}
