//! A retail disc image opened through the `xiso` crate, for the probes.

use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use anyhow::{Context, Result};
use xiso::Xiso;

pub struct Disc {
    iso: Xiso<BufReader<File>>,
}

impl Disc {
    pub fn open(path: &Path) -> Result<Self> {
        let f = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let iso = Xiso::open(BufReader::new(f)).with_context(|| format!("reading {} as an XDVDFS image", path.display()))?;
        Ok(Self { iso })
    }

    /// Every file and directory, paths `/`-separated from the root.
    pub fn entries(&mut self) -> Result<Vec<xiso::Entry>> {
        Ok(self.iso.entries()?)
    }

    /// One file's bytes by path (`/default.xbe`, `/halo/maps/...`).
    pub fn read(&mut self, path: &str) -> Result<Vec<u8>> {
        let e = self.iso.find(path).with_context(|| format!("finding {path}"))?;
        Ok(self.iso.read(&e)?)
    }

    pub fn read_entry(&mut self, e: &xiso::Entry) -> Result<Vec<u8>> {
        Ok(self.iso.read(e)?)
    }
}
