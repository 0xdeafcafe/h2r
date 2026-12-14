//! `cargo xtask gen <name> [args]`: the generators for checked-in data and
//! code that were Python scripts under `scripts/` (AGENTS.md, "No Python").
//! Each submodule owns one generator and its argument parsing.

use anyhow::{Result, bail};

mod clanker_kernel;
mod crash_census;
mod h3_def;
mod hs_gen;
mod medals;

pub const USAGE: &str = "\
cargo xtask gen <name> [args]

Generators:
  hs-gen          the HS builtin tables (hs_runtime host generated.rs and the
                  differential's generated_cases.rs)
  crash-census    the HS builtin crash census hs-gen reads
  h3-def          an H3 plugin XML to a defs/*.txt
  medals          the medal art (crates/formats/font/src/medals/art.rs)
  clanker-kernel  the Live bot web kernel module
";

pub fn run(args: &[String]) -> Result<bool> {
    let Some((name, rest)) = args.split_first() else {
        print!("{USAGE}");
        return Ok(true);
    };
    match name.as_str() {
        "hs-gen" => hs_gen::run(rest),
        "crash-census" => crash_census::run(rest),
        "h3-def" => h3_def::run(rest),
        "medals" => medals::run(rest),
        "clanker-kernel" => clanker_kernel::run(rest),
        n => bail!("unknown generator {n}\n\n{USAGE}"),
    }
}
