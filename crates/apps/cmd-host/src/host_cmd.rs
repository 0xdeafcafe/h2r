//! One light, playerless game process per Live host lease.

use anyhow::Result;
use cli_help::Help;

#[cfg(feature = "desktop")]
mod kits;
#[cfg(unix)]
mod lifecycle;
#[cfg(unix)]
mod live;
#[cfg(unix)]
mod pack;
#[cfg(unix)]
mod process;
#[cfg(unix)]
mod sim_run;
#[cfg(unix)]
mod supervisor;

static HELP: Help = Help {
    name: "h2 host",
    usage: &["h2 host run [OPTIONS]", "h2 host pack [OPTIONS]", "h2 host bundle --disc ISO --out DIR [OPTIONS]"],
    summary: "Run Live's dedicated multiplayer hosts: one match, a pack of matches, or the data bundle they read.",
    commands: &[
        ("run", "run the match of one host lease (h2 host run --help)"),
        ("pack", "run several leases' matches in one container (h2 host pack --help)"),
        ("bundle", "write the host data bundle from your own disc (h2 host bundle --help)"),
    ],
    options: &[],
    sections: &[(
        "ENVIRONMENT",
        &[
            ("H2_TOKEN", "the host's Live token (run)"),
            ("H2_DATA_URL", "where the host data bundle is downloaded from (run)"),
        ],
    )],
    examples: &[
        "h2 host run --lease hl-1 --live https://live.example --data-sha SHA256",
        "h2 host pack --max-matches 5 --data /var/h2/matches",
        "h2 host bundle --disc halo2.iso --out /tmp/host-data",
    ],
    see: &["docs/live/live-server/dedicated-host/dedicated-host.md"],
};

static HELP_BUNDLE: Help = Help {
    name: "h2 host bundle",
    usage: &["h2 host bundle --disc <ISO|DIR> --out DIR [OPTIONS]"],
    summary: "Write host-data.tar.zst and host-data.json from your own disc, for a host to download.",
    commands: &[],
    options: &[
        ("--disc <PATH>", "the disc: an XISO image or a folder of its files (required)"),
        ("--out <DIR>", "where to write the two bundle files (required)"),
        ("--stripped-maps <DIR>", "use a same-named, matching map from here instead of the disc's"),
        ("--sim-stores <DIR>", "take shared.h2store and single_player_shared.h2store from here"),
        ("--data <DIR>", "read bot nav data from DIR/bots (default: the data root h2 play uses)"),
        ("--no-bots", "leave the bot nav data out (excludes --data)"),
        ("--image <DIR>", "add the Linux game module (libh2game.so and its stamp) from DIR"),
        ("--tags <DIR>", "the tag tree the Firefight kits read (default: <data>/tags)"),
        ("--no-firefight", "leave the Firefight kits out; the host refuses Firefight matches"),
        ("--force", "overwrite an existing bundle"),
        ("--zstd-level <N>", "compression level, 1 to 21"),
    ],
    sections: &[],
    examples: &[
        "h2 host bundle --disc halo2.iso --out /tmp/host-data",
        "h2 host bundle --disc halo2.iso --out /tmp/host-data --image ship/deploy/host/stage/image",
    ],
    see: &["docs/live/live-server/dedicated-host/dedicated-host.md"],
};

pub fn run(args: Vec<String>) -> Result<()> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("run") => {
            #[cfg(unix)]
            return supervisor::run(args);
            #[cfg(not(unix))]
            anyhow::bail!("h2 host run requires Unix process and socket support");
        }
        Some("pack") => {
            #[cfg(unix)]
            return pack::run(args);
            #[cfg(not(unix))]
            anyhow::bail!("h2 host pack requires Unix process and socket support");
        }
        Some("bundle") => {
            let args: Vec<String> = args.collect();
            if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
                HELP_BUNDLE.exit();
            }
            #[cfg(feature = "desktop")]
            let prepare = Some(kits::prepare as host_data::PrepareKits);
            #[cfg(not(feature = "desktop"))]
            let prepare = None;
            host_data::bundle_cmd(args, prepare)
        }
        Some("-h" | "--help") => HELP.exit(),
        None => Err(HELP.error("expected `run`, `pack` or `bundle`")),
        Some(other) => Err(HELP.error(format!("unknown command `{other}`"))),
    }
}

#[cfg(test)]
mod tests {
    /// The shared caches and optional multiplayer headers for bundle tests.
    pub(super) fn write_disc(root: &std::path::Path, multiplayer: &[&str]) -> std::path::PathBuf {
        let disc = root.join("disc");
        std::fs::create_dir_all(disc.join("maps")).unwrap();
        std::fs::write(disc.join("default.xbe"), b"XBEH synthetic").unwrap();
        let shared = [("mainmenu", 2u32), ("shared", 3), ("single_player_shared", 4)];
        for (map, kind) in shared.into_iter().chain(multiplayer.iter().map(|&name| (name, 1))) {
            let mut bytes = vec![0u8; 0x800];
            bytes[..4].copy_from_slice(b"daeh");
            bytes[4..8].copy_from_slice(&8u32.to_le_bytes());
            bytes[0x140..0x144].copy_from_slice(&kind.to_le_bytes());
            bytes[0x198..0x198 + map.len()].copy_from_slice(map.as_bytes());
            bytes[0x7fc..0x800].copy_from_slice(b"toof");
            std::fs::write(disc.join(format!("maps/{map}.map")), bytes).unwrap();
        }
        disc
    }

    #[test]
    fn help_documents_every_flag() {
        // The bundle flags are parsed in the host-data crate (host_data::bundle_cmd).
        cli_help::assert_help_documented!(
            [super::HELP, super::HELP_BUNDLE],
            &[
                "--disc", "--out", "--stripped-maps", "--sim-stores", "--data", "--no-bots", "--image", "--tags",
                "--no-firefight", "--force", "--zstd-level"
            ]
        );
    }
}
