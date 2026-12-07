//! `h2 sim store`: builds the per-map stores a sim or light host can
//! serve instead of the disc (crates/runtime/vfs/src/sim_store.rs,
//! docs/live/sim-bench/sim.md "Sim stores").
//!
//! One recording covers the build: run the sim once with
//! `H2_SIM_STORE_RECORD=<file>` (each run merges into the file), then
//! `h2 sim store build <map|all> --disc ISO --out DIR --reads <file>`.

use std::{
    collections::BTreeMap,
    fs::File,
    io::BufReader,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use cli_help::Help;
use vfs::sim_store::{self, BuildError};

static HELP: Help = Help {
    name: "h2 sim store",
    usage: &["h2 sim store build <MAP|all> --disc <ISO> --out <DIR> --reads <FILE>"],
    summary: "Pack the disc bytes a sim run read into per-map stores a sim or light host serves instead of the disc.",
    commands: &[
        ("build <MAP|all>", "write DIR/MAP.h2store for a map (all: every map the recording holds)"),
    ],
    options: &[
        ("--disc <PATH>", "the disc the stores are checked against, byte for byte"),
        ("--out <DIR>", "where to write the stores"),
        ("--reads <FILE>", "the recording of byte ranges the sim read"),
    ],
    sections: &[
        ("ENVIRONMENT", &[
            ("H2_SIM_STORE_RECORD", "FILE: a sim run writes the ranges it reads there (runs merge)"),
            ("H2_SIM_STORE", "DIR: a sim or light host serves maps from these stores, never the disc"),
        ]),
    ],
    examples: &[
        "h2 sim store build lockout --disc halo2.iso --out /tmp/stores --reads /tmp/reads.txt",
        "h2 sim store build all --disc halo2.iso --out /tmp/stores --reads /tmp/reads.txt",
    ],
    see: &["docs/live/sim-bench/sim.md"],
};

pub fn run(args: Vec<String>) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        HELP.exit();
    }
    let mut it = args.into_iter();
    match it.next().as_deref() {
        Some("build") => build(it.collect()),
        Some(other) => Err(HELP.error(format!("unknown command `{other}`; expected `build`"))),
        None => Err(HELP.error("expected `build`")),
    }
}

fn build(args: Vec<String>) -> Result<()> {
    let mut which = None;
    let mut disc = None;
    let mut out = None;
    let mut reads_file = None;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--disc" => disc = Some(PathBuf::from(val()?)),
            "--out" => out = Some(PathBuf::from(val()?)),
            "--reads" => reads_file = Some(PathBuf::from(val()?)),
            "-h" | "--help" => HELP.exit(),
            _ if which.is_none() && !a.starts_with('-') => which = Some(a),
            _ => return Err(HELP.unknown(&a)),
        }
    }
    let which = which.ok_or_else(|| HELP.error("name a map, or `all`"))?;
    let disc = disc.ok_or_else(|| HELP.error("--disc names the ISO"))?;
    let out = out.ok_or_else(|| HELP.error("--out names the store directory"))?;
    let reads_file = reads_file.ok_or_else(|| HELP.error("--reads names the recording"))?;
    let reads = read_recording(&reads_file)?;
    let maps = match which.as_str() {
        "all" => {
            let all = sim_store::recorded_maps(&reads);
            if all.is_empty() {
                bail!("{}: the recording holds no map reads", reads_file.display());
            }
            all
        }
        map => vec![map.to_ascii_lowercase()],
    };
    std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
    let mut built = 0;
    for map in &maps {
        let ranges = sim_store::ranges_for(&reads, map);
        let path = out.join(format!("{map}.{}", sim_store::EXTENSION));
        match sim_store::build(&disc, map, &ranges, &path) {
            Ok(b) => {
                println!(
                    "sim store: {map}: {} range(s), {} MiB of {} MiB ({:.0}%) -> {}",
                    b.ranges,
                    b.store_len / (1 << 20),
                    b.logical_len / (1 << 20),
                    100.0 * b.store_len as f64 / b.logical_len as f64,
                    path.display()
                );
                built += 1;
            }
            Err(e @ (BuildError::NoReads(_) | BuildError::MapNotOnDisc(_))) => {
                // One missing map in `all` is reported, not fatal: the rest
                // still build. A named map must be there or the run fails.
                if maps.len() == 1 {
                    return Err(anyhow::anyhow!("{e}"));
                }
                eprintln!("sim store: {e}");
            }
            Err(e) => return Err(anyhow::anyhow!("{e}")),
        }
    }
    anyhow::ensure!(built > 0, "no store built");
    Ok(())
}

fn read_recording(path: &Path) -> Result<BTreeMap<String, Vec<(u64, u64)>>> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    sim_store::parse_reads(BufReader::new(file))
        .map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}
