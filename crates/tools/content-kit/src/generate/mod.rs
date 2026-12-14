//! The content generators that were Python scripts under `scripts/`
//! (AGENTS.md, "No Python"): atlases, synthesised sounds, UI art jobs and the
//! announcer mix. Run through `cargo run -p content-kit --bin content-gen`.

use anyhow::{Result, bail};

mod announcer_mix;
mod flood_pod_atlas;
mod paint;
mod png;
mod pogo_atlas;
mod pogo_sounds;
mod ui_art;

pub const USAGE: &str = "\
content-gen <name> [args]

  pogo-atlas        paint content/pogo/models/<style>.png (--check)
  pogo-sounds       synthesise the Pogo Stick WAVs (--check)
  flood-pod-atlas   paint content/flood-pod/flood_pod.png (--check)
  ui-art            run the jobs in content/ui/art/generate.yaml
  announcer-mix     level the announcer lines
";

pub fn run(args: &[String]) -> Result<bool> {
    let Some((name, rest)) = args.split_first() else {
        print!("{USAGE}");
        return Ok(true);
    };
    match name.as_str() {
        "pogo-atlas" => pogo_atlas::run(rest),
        "pogo-sounds" => pogo_sounds::run(rest),
        "flood-pod-atlas" => flood_pod_atlas::run(rest),
        "ui-art" => ui_art::run(rest),
        "announcer-mix" => announcer_mix::run(rest),
        n => bail!("unknown generator {n}\n\n{USAGE}"),
    }
}
