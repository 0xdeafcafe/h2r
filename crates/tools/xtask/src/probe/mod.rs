//! `cargo xtask probe <name> [args]`: the research tables that read the
//! disc, map files, the XBE or the call graph (docs/dev/build-speed.md,
//! "Probes"). Each probe is one module with `run(args) -> Result<bool>`;
//! `Ok(false)` is exit status 1, an `Err` is 2.

mod attribute;
mod coop_roster;
mod disc;
mod engine_map;
mod fp_rig;
mod gametype_settings;
mod h1_emitters;
mod h2map;
mod h3map;
mod night_reference;
mod overlay_table;
mod owner_map;
mod particle_census;
mod render_method;
mod sandbox_inventory;
mod sim_liveness;
mod sqlite;
mod water_ripple;

use anyhow::{Result, bail};

const USAGE: &str = "\
cargo xtask probe <name> [args]

Probes (each prints its own usage with no arguments or --help):
  attribute               attribute an H2_PROFILE run's samples to code families
  engine-map              the engine map's numbers from the call and data graph
  overlay-table           the ownership overlay's table
  sim-liveness            register liveness at the object-update entries
  particle-census         the static particle-walk refusals and what they block
  h3-render-method        Halo 3 render methods of a retail map
  h3-water-ripple         Halo 3 water ripple and underwater path pieces
  h3-gametype-settings    Halo 3 game variant settings from the disc
  h3-sandbox-inventory    the Halo 3 multiplayer sandbox inventory
  fp-sprint-pose          per-frame rotations of a first-person jmad animation
  night-reference         the night reference's numbers off the discs
  h1-emitters             Halo 1 shaders with radiosity power, per map
  coop-roster             the player representations of every campaign map
";

pub fn run(args: &[String]) -> Result<bool> {
    let Some((name, rest)) = args.split_first() else {
        print!("{USAGE}");
        return Ok(true);
    };
    match name.as_str() {
        "attribute" => attribute::run(rest),
        "engine-map" => engine_map::run(rest),
        "overlay-table" => overlay_table::run(rest),
        "sim-liveness" => sim_liveness::run(rest),
        "particle-census" => particle_census::run(rest),
        "h3-render-method" => render_method::run(rest),
        "h3-water-ripple" => water_ripple::run(rest),
        "h3-gametype-settings" => gametype_settings::run(rest),
        "h3-sandbox-inventory" => sandbox_inventory::run(rest),
        "fp-sprint-pose" => fp_rig::run(rest),
        "night-reference" => night_reference::run(rest),
        "h1-emitters" => h1_emitters::run(rest),
        "coop-roster" => coop_roster::run(rest),
        "-h" | "--help" | "help" => {
            print!("{USAGE}");
            Ok(true)
        }
        other => bail!("unknown probe {other}\n\n{USAGE}"),
    }
}
