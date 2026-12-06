//! The policy gate (decision D4c): disc pixels and renders may go to a
//! cloud provider; nothing else of the disc may, and a cloned voice never
//! leaves the machine. A local provider is never refused, except that a
//! job steered by a reference brief takes no disc input at all, to any
//! provider (docs/apps/studio/visual-bible.md, "For AI asset tools").

use super::AiError;
use super::provider::{Media, Origin, Privacy, Request};

/// `Err(DiscUpload)` when `req` would send something that must stay here
/// to a provider of class `privacy`, or names a brief and has an input of
/// origin disc.
pub fn check(req: &Request, privacy: Privacy) -> Result<(), AiError> {
    if req.brief.is_some()
        && let Some(input) = req.inputs.iter().find(|i| i.origin == Origin::Disc)
    {
        return Err(AiError::DiscUpload(format!(
            "{} is from the disc: a job with a reference brief takes pictures of ours only",
            input.path.display()
        )));
    }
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
