//! The Draft of a tool whose preview was only the game
//! (`bench.stage {tool}`, docs/apps/studio/benches.md, "One shape").
//!
//! A Draft is Studio's own picture of the open document, drawn at once and
//! with no game, from the document as it stands (edits not yet saved
//! included). [`super::Api::call`] runs it before `bench.stage` when the call
//! names a `tool`, because the picture is another provider's: the Draft is
//! drawn by that tool's method and the stage hands on its answer.
//!
//! | tool | document | picture |
//! |---|---|---|
//! | `vr_grip` | the open VR grip | `model.grip_draft`: the weapon's model, side and top, with the hand, contact, barrel axis and muzzle marked |
//!
//! The HUD and Screen benches draw their own Drafts (`hud.render`,
//! `ui.render`); the shader tab's preview is already a Draft.
use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{Api, P, RpcError, err};
use crate::App;

/// Tools with a Draft of their own, for the error that lists them.
pub const TOOLS: &[&str] = &["vr_grip"];

/// The params of `bench.stage` that go on to the tool's own method.
const PASS: &[&str] = &["map", "pogo", "scene", "variant", "character", "biped", "hands", "size"];

/// Refuses a tool that has no Draft.
pub fn check_tool(tool: &str) -> Result<(), RpcError> {
    if TOOLS.contains(&tool) {
        Ok(())
    } else {
        Err(err(
            code::INVALID_PARAMS,
            format!("tool: {} have a Draft, not {tool:?}", TOOLS.join(", ")),
        ))
    }
}

/// Draws `tool`'s Draft and writes it as a PNG. `p` is `bench.stage`'s
/// params: `doc` (the tool's open tab, default the first open), `out` and
/// those the tool's method takes ([`PASS`]).
pub fn make(api: &mut Api, app: &mut App, tool: &str, p: &P) -> Result<Value, RpcError> {
    check_tool(tool)?;
    let (name, doc) = app
        .grip_draft_doc(p.opt_str("doc")?)
        .map_err(|why| err(code::NO_DOCUMENT, why))?;
    doc.check()
        .map_err(|why| err(code::INVALID_PARAMS, format!("the grip has no Draft: {why}")))?;
    let out = match p.opt_str("out")? {
        Some(o) => PathBuf::from(o),
        None => studio_proto::output_dir()
            .join("bench")
            .join(format!("{name}_vr_grip_draft.png")),
    };
    let mut call = json!({"tag": doc.weapon, "grip": doc, "out": out.display().to_string()});
    for key in PASS {
        if let Some(v) = p.get(key) {
            call[*key] = v.clone();
        }
    }
    let mut drawn = api.call(app, m::MODEL_GRIP_DRAFT, call)?;
    drawn["tool"] = json!(tool);
    drawn["asset"] = json!(name);
    drawn["covered"] = drawn["model_pixels"].clone();
    Ok(drawn)
}
