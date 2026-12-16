//! The `render.*` methods over state core keeps: their names are the
//! render protocol's (`agent-proto-render`), which core does not depend on,
//! so they are registered here (docs/extensions/agent/agent-api.md,
//! "Protocol crates").
//!
//! - `render.marks`: where the window drew the world marks
//!   ([`game_core::world_lines::marks_json`]).
//! - `render.coop_look`: co-op look prediction's frames
//!   ([`crate::coop_look::LookReader`]).

use agent::{Access, Agent};
#[cfg(feature = "gpu")]
use agent_proto::{RpcError, code};
use agent_proto_render::method;
#[cfg(feature = "gpu")]
use timeline::host_clock::Instant;

/// `render.marks` (docs/extensions/agent/agent-api.md, "render.marks"):
/// where the window drew the world marks on its last presents. The first
/// call arms the window's probe ([`gfx::world_lines::probe`]); every call
/// returns the presents kept since.
#[cfg(feature = "gpu")]
pub fn add_marks(agent: &Agent) {
    agent.add_method(method::RENDER_MARKS, Access::Read, |v| {
        if !(v.is_null() || v.as_object().is_some_and(|o| o.is_empty())) {
            return Err(RpcError::new(code::INVALID_PARAMS, "render.marks takes no params"));
        }
        Ok(game_core::world_lines::marks_json(&gfx::world_lines::probe::PRESENTED, Instant::now()))
    });
}

/// `render.coop_look`: what co-op look prediction did, over the reader
/// `crate::coop_look::install` returned.
pub fn add_coop_look(agent: &Agent, look: crate::coop_look::LookReader) {
    agent.add_method(method::COOP_LOOK, Access::Read, move |p| look.read(p));
}
