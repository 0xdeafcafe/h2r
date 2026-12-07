//! `h2 maps install`, which runs the game's own installer
//! (`boot::new_maps`), and the disc map readers `ui` shares with the
//! tools. The other map and tag commands are in `h2-tools`
//! (crates/apps/h2-tools/src/maps.rs, docs/apps/h2-tools/cli-tools.md).
use std::path::PathBuf;

use anyhow::Result;
use cli_help::Help;

pub(crate) use cli_common::{disc_map, load_map};

static HELP: Help = Help {
    name: "h2 maps install",
    usage: &["h2 maps install [--data <PATH>] [--disc <PATH>]"],
    summary: "Install the map packages as content offers and list them in the game's map list.",
    commands: &[],
    options: &[
        ("--data <PATH>", "the data folder to install into (default: the data root)"),
        ("--disc <PATH>", "the Halo 2 disc (default: the repo disc)"),
    ],
    sections: &[],
    examples: &["h2 maps install", "h2 maps install --disc disc/halo2.iso --data /tmp/h2data"],
    see: &["docs/apps/h2-tools/cli-tools.md"],
};

/// `h2 maps install` writes content offers for installed map packages.
/// The boot reconstructs the same offers and mounts their map paths.
pub(super) fn install(args: &[String]) -> Result<()> {
    let (mut data, mut disc) = (None, None);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--data" => {
                data = Some(PathBuf::from(
                    it.next().ok_or_else(|| HELP.error("--data needs a directory"))?,
                ))
            }
            "--disc" => {
                disc = Some(PathBuf::from(
                    it.next().ok_or_else(|| HELP.error("--disc needs an ISO path"))?,
                ))
            }
            "-h" | "--help" => HELP.exit(),
            _ => return Err(HELP.unknown(a)),
        }
    }
    let data = data.unwrap_or_else(content::store::default_data_root);
    let disc = match disc {
        Some(d) => d,
        None => super::default_disc()?,
    };
    let r = boot::new_maps::install(&data, &mut boot::new_maps::IsoDisc::new(&disc))?;
    for n in &r.notices {
        println!("{n}");
    }
    for (name, offer, id) in &r.installed {
        println!(
            "{name}: map id {id:#x}, {}",
            vfs::Config::new(&data, boot::new_maps::HALO2_TITLE)
                .content_dir(*offer)
                .display()
        );
    }
    for p in &r.removed {
        println!("removed {}", p.display());
    }
    for s in &r.skipped {
        println!("skipped {s}");
    }
    println!(
        "{} package map(s) in the map list, {} removed",
        r.installed.len(),
        r.removed.len()
    );
    if r.overflow != 0 {
        println!("{} mods not shown, list full", r.overflow);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}
