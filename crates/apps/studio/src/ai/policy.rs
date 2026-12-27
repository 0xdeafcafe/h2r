//! Automation cannot send a protected picture. The Make page handles a
//! person's explicit send. Cloned voices are local to the machine.

use super::AiError;
use super::provider::{Media, Origin, Privacy, Request};
use crate::asset_maker::references::{self, Send};

pub fn check(req: &Request, privacy: Privacy) -> Result<(), AiError> {
    if privacy == Privacy::Cloud && req.voice_clone {
        return Err(AiError::DiscUpload(format!(
            "a cloned voice stays on this machine: {} is a cloud provider",
            req.provider
        )));
    }
    for input in &req.inputs {
        let marked = std::fs::File::open(&input.path)
            .and_then(content::disc_mark::read_holds)
            .unwrap_or(false);
        let origin = if input.origin == Origin::Disc || marked {
            references::Origin::Disc
        } else {
            references::Origin::Own
        };
        let media = if input.media == Media::Pixels {
            references::Media::Picture
        } else {
            references::Media::Other
        };
        references::access(origin, &[], media, Send::Api)
            .map_err(|why| AiError::DiscUpload(format!("{}: {why}", input.path.display())))?;
    }
    Ok(())
}
