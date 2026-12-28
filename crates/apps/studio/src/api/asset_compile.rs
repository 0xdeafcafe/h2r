//! The vehicle compiler command, shared by the command bar and the socket.

use ::asset_compile::Report;
use asset_flow::doc::is_name;
use serde_json::json;
use studio_proto::code;

use super::{MethodDef, P, Reply, def, err};
use crate::App;

pub(super) const NAME: &str = "asset.compile";

pub(super) const METHOD: MethodDef = def(
    NAME,
    "Compile a vehicle document and its GLB from the active package into the open level as one undo step. Save keeps the vehicle in the package. A refusal names the field or mark to mend",
    r#"{"asset":"string (the document's name, or asset:<name>)"}"#,
    r#"{"asset":"string","package":"string","made":"[tag]","borrowed":"[{slot,from}]","refused":"[{field,why,fix}]","checks":"object","notes":"[string]"}"#,
    r#"{"asset":"fixture_vehicle"}"#,
);

pub(super) fn call(app: &mut App, p: &P) -> Reply {
    let id = p.str("asset")?;
    let name = id.strip_prefix("asset:").unwrap_or(id);
    if !is_name(name) {
        return Err(err(code::INVALID_PARAMS, "asset needs a name of up to 31 letters, digits or underscores."));
    }
    let package = app.patch_package(None);
    let compiled = app.compile_asset(&package, name).map_err(|issue| {
        let mut error = err(code::REFUSED, issue.to_string());
        error.data = Some(said(name, &package, Report { refused: vec![issue], ..Report::default() }));
        error
    })?;
    Ok(said(name, &package, compiled))
}

fn said(name: &str, package: &str, compiled: Report) -> serde_json::Value {
    let mut report = json!(compiled);
    report["asset"] = json!(name);
    report["package"] = json!(package);
    report
}
