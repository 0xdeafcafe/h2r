//! Device builds stage only the offers in a fresh directory. The title
//! update and desktop tag store never go into an app bundle.
use std::path::PathBuf;

use anyhow::{Result, bail};
use cli_common::safe_out::OutDir;

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [disc, data] = args.as_slice() else {
        bail!("usage: device-mappack <mappack.iso> <staging directory>");
    };
    let mut iso = cli_common::open_iso(disc)?;
    let plan = map_pack::Plan::from_entries(&iso.entries()?)?;
    let packages = map_pack::layout(&mut iso, &plan)?;
    let out = OutDir::new(data, false)?.protecting(disc);
    let files = map_pack::write_offers(&mut iso, &packages, &out, data, false)?;
    println!("Staged {} Map Pack offers ({} files)", packages.len(), files.len());
    Ok(())
}
