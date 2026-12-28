//! What h2studio does with a variant beside its document: the own game in
//! Forge takes each edit as it is made (docs/apps/studio/game-view.md, "Forge
//! in the own game"), and Live takes the variant. The page has neither
//! (`app/browser/forge.rs`).
use super::*;
use crate::play::pair::Request;

impl App {
    /// Run `action` when it needs no open variant. Else it is handed back.
    pub(super) fn forge_outside(&mut self, action: ForgeAction) -> Option<ForgeAction> {
        match action {
            ForgeAction::Tool(tool) => self.pairing.requests.push(Request::ForgeTool(tool)),
            ForgeAction::Preview => self.preview_request(),
            ForgeAction::Upload { preview } => self.forge_upload_start(preview.as_deref()),
            other => return Some(other),
        }
        None
    }

    pub(super) fn forge_propose(&mut self, op: Op) {
        self.pairing.requests.push(Request::ForgePropose(op));
    }

    pub(super) fn forge_propose_batch(&mut self, ops: Vec<Op>) {
        self.pairing.requests.push(Request::ForgeProposeBatch(ops));
    }

    /// The kinds the Browser lists beside the variants.
    pub(super) fn forge_kinds() -> Value {
        json!(super::super::assets::kind_names())
    }

    /// Whether the own game runs in Forge and is paired, so the document's
    /// edits drive it.
    pub fn forge_game(&self) -> bool {
        self.pairing
            .link
            .as_deref()
            .and_then(|l| l.own.as_ref())
            .is_some_and(|o| o.forge && o.running)
    }

    pub(crate) fn forge_tool_off(&self) -> Option<&str> {
        if !self.forge_game() {
            return Some("Start this level in Forge to use the monitor's tools");
        }
        self.pairing.link.as_ref().and_then(|link| link.forge_tool_off.as_deref())
    }
}
