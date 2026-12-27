//! The host's Bonjour name on the LAN. A driver finds the host by it
//! (`h2_lab_client::discovery`); it yields an address only.

use anyhow::Result;
#[cfg(target_os = "macos")]
use anyhow::{Context, ensure};

#[cfg(target_os = "macos")]
pub use h2_lab_client::discovery::{Advertisement, advertise};

pub fn default_name() -> Result<String> {
    #[cfg(target_os = "macos")]
    {
        use std::process::Command;

        let output = Command::new("/usr/sbin/scutil")
            .args(["--get", "LocalHostName"])
            .output()
            .context("reading the Mac's LocalHostName")?;
        ensure!(
            output.status.success(),
            "no LocalHostName; give the lab a Bonjour name with --name"
        );
        let name = String::from_utf8(output.stdout)?;
        let name = name.trim();
        ensure!(!name.is_empty(), "empty LocalHostName; specify --name");
        Ok(name.into())
    }
    #[cfg(not(target_os = "macos"))]
    anyhow::bail!("only a Mac advertises a lab; without --name, drivers connect to its address");
}

#[cfg(not(target_os = "macos"))]
pub struct Advertisement;

#[cfg(not(target_os = "macos"))]
pub fn advertise(_: &str, _: u16) -> Result<Advertisement> {
    anyhow::bail!("only a Mac advertises a lab; drivers connect to its address");
}
