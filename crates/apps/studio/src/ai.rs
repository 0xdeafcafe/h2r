//! Studio's shared AI layer (docs/apps/studio/agent-api/agent-api-media.md, "AI jobs").
//!
//! One place for every generator: a [`provider::Provider`] trait with a
//! privacy class, keys read from the Keychain at send time ([`keys`]), a
//! policy gate ([`policy`]), jobs with progress and cancel ([`jobs::Hub`]),
//! a cache ([`cache`]), a provenance record on each output
//! ([`provenance`]) and a monthly budget ([`budget`]). [`chat`] is the same
//! idea for a chat model that calls tools, and [`tools`] turns the agent
//! API's method table into those tools.
//!
//! The `ai.*` agent API over it is `api/ai.rs`.

pub mod budget;
pub mod cache;
pub mod chat;
pub mod guide;
pub mod jobs;
pub mod keys;
pub mod policy;
pub mod provenance;
pub mod provider;
pub mod providers;
pub mod session;
pub mod tools;

pub use jobs::{Hub, JobInfo, JobState};
pub use provider::{Cost, Ctx, Input, Kind, Media, Origin, Output, Privacy, Provider, Request};

use std::fmt;

/// Why an AI call did not give a result. The message never holds a key.
#[derive(Clone, Debug, PartialEq)]
pub enum AiError {
    /// No provider has that id.
    NoProvider(String),
    /// The provider does not make that kind.
    Unsupported(String),
    /// The request is malformed.
    BadRequest(String),
    /// An input that must stay on this machine was aimed at a cloud provider.
    DiscUpload(String),
    /// The month's cap for the provider would be passed.
    OverBudget(String),
    /// No key, or the service refused it.
    Unauthenticated(String),
    /// The service's quota or rate limit.
    Quota(String),
    /// The job was cancelled.
    Cancelled,
    /// Anything else the service or the transport did.
    Failed(String),
    /// No such job or asset.
    NotFound(String),
}

impl AiError {
    /// The error's name, as the agent API reports it.
    pub fn code(&self) -> &'static str {
        match self {
            AiError::NoProvider(_) => "ai.no_provider",
            AiError::Unsupported(_) => "ai.unsupported",
            AiError::BadRequest(_) => "ai.bad_request",
            AiError::DiscUpload(_) => "ai.disc_upload",
            AiError::OverBudget(_) => "ai.over_budget",
            AiError::Unauthenticated(_) => "ai.no_key",
            AiError::Quota(_) => "ai.quota",
            AiError::Cancelled => "ai.cancelled",
            AiError::Failed(_) => "ai.failed",
            AiError::NotFound(_) => "ai.not_found",
        }
    }

    pub fn message(&self) -> String {
        match self {
            AiError::NoProvider(m)
            | AiError::Unsupported(m)
            | AiError::BadRequest(m)
            | AiError::DiscUpload(m)
            | AiError::OverBudget(m)
            | AiError::Unauthenticated(m)
            | AiError::Quota(m)
            | AiError::Failed(m)
            | AiError::NotFound(m) => m.clone(),
            AiError::Cancelled => "cancelled".to_owned(),
        }
    }
}

impl fmt::Display for AiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl std::error::Error for AiError {}

#[cfg(test)]
mod tests;
