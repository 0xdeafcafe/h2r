//! The policy gate (decision D4c): disc pixels and renders may go to a
//! cloud provider; nothing else of the disc may, and a cloned voice never
//! leaves the machine. A local provider is never refused.

use super::AiError;
use super::provider::{Media, Origin, Privacy, Request};

/// `Err(DiscUpload)` when `req` would send something that must stay here
/// to a provider of class `privacy`.
pub fn check(req: &Request, privacy: Privacy) -> Result<(), AiError> {
    if privacy == Privacy::Local {
        return Ok(());
    }
    if req.voice_clone {
        return Err(AiError::DiscUpload(format!(
            "a cloned voice stays on this machine: {} is a cloud provider",
            req.provider
        )));
    }
    for input in &req.inputs {
        if input.origin != Origin::Disc {
            continue;
        }
        match input.media {
            Media::Pixels => {}
            Media::Audio | Media::Other => {
                return Err(AiError::DiscUpload(format!(
                    "{} is disc {} and stays on this machine: {} is a cloud provider",
                    input.path.display(),
                    input.media.name(),
                    req.provider
                )));
            }
        }
    }
    Ok(())
}
