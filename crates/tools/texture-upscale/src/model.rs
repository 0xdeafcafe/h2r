//! Fetch and verify the pinned weights in Studio before starting inference.
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{io::Read, path::Path, time::Duration};

pub const SHA: &str = "8dc7edb9ac80ccdc30c3a5dca6616509367f05fbc184ad95b731f05bece96292";
pub const BYTES: u64 = texture_upscale_wire::WEIGHTS_BYTES as u64;
const URL: &str =
    "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/realesr-general-x4v3.pth";
const FILE: &str = "realesr-general-x4v3.pth";

fn verify(bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() as u64 == BYTES && format!("{:x}", Sha256::digest(bytes)) == SHA,
        "Wrong model size or checksum. Remove {FILE} and try again."
    );
    Ok(())
}

pub(super) fn weights(root: &Path) -> Result<Vec<u8>> {
    let path = root.join("models").join(FILE);
    if path.try_exists()? {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(BYTES + 1)
            .read_to_end(&mut bytes)?;
        verify(&bytes)?;
        return Ok(bytes);
    }
    // Constant public URL. No identifiers, telemetry or disc information.
    let mut bytes = Vec::new();
    ureq::AgentBuilder::new()
        .https_only(true)
        .timeout(Duration::from_secs(90))
        .build()
        .get(URL)
        .call()
        .context("Could not fetch the model. Choose Sharpen for offline use.")?
        .into_reader()
        .take(BYTES + 1)
        .read_to_end(&mut bytes)?;
    verify(&bytes)?;
    texture_pack::atomic(&path, &bytes)?;
    Ok(bytes)
}

pub fn cached(root: &Path) -> bool {
    root.join("models")
        .join(FILE)
        .metadata()
        .is_ok_and(|m| m.len() == BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_weights() {
        assert!(verify(&[0; 16]).is_err());
    }
}
