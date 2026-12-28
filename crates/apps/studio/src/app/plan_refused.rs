//! Why a call on a block-out's plan was refused, as the agent API answers it
//! (`app::blockout_plan`, `app::plan_draft`, `app::plan_marks`). The browser
//! has no such API, and shows the words alone.

#[cfg(feature = "native")]
pub(super) use crate::api::err;
#[cfg(feature = "native")]
pub(super) use studio_proto::code;

/// Those of `studio_proto::code` that a plan is refused with.
#[cfg(not(feature = "native"))]
pub(super) mod code {
    pub use agent_proto::code::INVALID_PARAMS;
    pub const NO_DOCUMENT: i64 = 10;
    pub const REFUSED: i64 = 11;
    pub const FAILED: i64 = 14;
}

#[cfg(not(feature = "native"))]
pub(super) fn err(code: i64, message: impl Into<String>) -> agent_proto::RpcError {
    agent_proto::RpcError::new(code, message)
}
