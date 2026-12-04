//! The Draft of a tool whose preview was only the game
//! (`bench.stage {tool}`, docs/apps/studio/benches.md, "One shape").
//!
//! A Draft is Studio's own picture of the open document, drawn at once and
//! with no game, from the document as it stands (edits not yet saved
//! included). Each tool here has one function from its document to a
//! picture; `bench.stage` writes the PNG, and the tool's window draws the
//! same primitives inline.
//!
//! | tool | document | picture |
//! |---|---|---|
//! | `vr_grip` | the open VR grip | `app::grip_draft`: the weapon's barrel, the hand and the contact, side and top |
//!
//! The HUD and Screen benches draw their own Drafts (`hud.render`,
//! `ui.render`); the shader tab's preview is already a Draft.
use std::path::PathBuf;

use serde_json::{Value, json};
use studio_proto::code;

use super::{P, RpcError, err};
use crate::App;
use crate::app::grip_draft::{Draft, SIZE};

/// Tools with a Draft of their own, for the error that lists them.
pub const TOOLS: &[&str] = &["vr_grip"];

/// Draws `tool`'s Draft and writes it as a PNG. `p` is `bench.stage`'s
/// params: `doc` (the tool's open tab, default the first open) and `out`.
pub fn make(app: &App, tool: &str, p: &P) -> Result<Value, RpcError> {
    match tool {
        "vr_grip" => vr_grip(app, p),
        other => Err(err(
            code::INVALID_PARAMS,
            format!("tool: {} have a Draft, not {other:?}", TOOLS.join(", ")),
        )),
    }
}

fn vr_grip(app: &App, p: &P) -> Result<Value, RpcError> {
    let (name, doc) = app
        .grip_draft_doc(p.opt_str("doc")?)
        .map_err(|why| err(code::NO_DOCUMENT, why))?;
    let draft = Draft::of(&doc).ok_or_else(|| {
        err(
            code::INVALID_PARAMS,
            format!("the grip has no Draft: {}", doc.check().err().unwrap_or_default()),
        )
    })?;
    let out = match p.opt_str("out")? {
        Some(o) => PathBuf::from(o),
        None => studio_proto::output_dir()
            .join("bench")
            .join(format!("{name}_vr_grip_draft.png")),
    };
    super::docs::outside_git(&out)?;
    let rgba = draft.rasterize();
    crate::headless::write_png(&out, &rgba, SIZE[0], SIZE[1])
        .map_err(|e| err(code::FAILED, format!("{e:#}")))?;
    Ok(json!({
        "path": out.display().to_string(),
        "width": SIZE[0],
        "height": SIZE[1],
        "covered": Draft::covered(&rgba),
        "tool": "vr_grip",
        "asset": name,
    }))
}
