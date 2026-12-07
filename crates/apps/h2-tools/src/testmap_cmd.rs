//! `h2 testmap`: a small test map from an existing `.map` and a JSON edit
//! script (`scenario_edit::script`; docs/extensions/agent/agent-api.md, phase 5).
//! Writes a new map and prints what the script did as JSON. Never touches
//! the source, never runs the game.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use cli_help::Help;

pub(crate) static HELP: Help = Help {
    name: "h2 testmap",
    usage: &["h2 testmap SOURCE.map SCRIPT.json --out <NEW.map> [--force]"],
    summary: "Run a JSON edit script over a map's placements and save the result as a new map.",
    commands: &[],
    options: &[
        ("--out <PATH>", "the new map to write (required)"),
        ("--force", "replace the new map if it exists"),
    ],
    sections: &[
        (
            "ARGUMENTS",
            &[
                ("SOURCE.map", "the map to start from; never changed"),
                ("SCRIPT.json", "the edit script; `-` reads it from standard input"),
            ],
        ),
        (
            "EDIT SCRIPT OPS",
            &[
                ("clear", r#"{"op": "clear", "blocks": "all"}"#),
                ("keep", r#"{"op": "keep", "block": "starting_locations", "indices": [0]}"#),
                ("add", r#"{"op": "add", "block": "weapons", "like": 0, "set": {"position": [1, 2, 0.5]}}"#),
                ("set", r#"{"op": "set", "block": "starting_locations", "index": 0, "set": {"facing": 1.57}}"#),
                ("remove", r#"{"op": "remove", "block": "scenery", "index": 3}"#),
                ("allow_growth", r#"top level, after "ops": true or false (default false)"#),
            ],
        ),
        (
            "BLOCKS",
            &[
                ("scenery, vehicles", "placements"),
                ("equipment, weapons", "placements"),
                ("machines, sound_scenery, crates", "placements"),
                ("starting_locations, netgame_flags", "multiplayer rows"),
                ("netgame_equipment, starting_equipment", "multiplayer rows"),
            ],
        ),
        ("ENVIRONMENT", &[("H2_MAP_DIR", "set it to the new map's folder to load the result in the game")]),
    ],
    examples: &["h2 testmap lockout.map edits.json --out /tmp/maps/lockout.map", "cat edits.json | h2 testmap lockout.map - --out /tmp/maps/lockout.map"],
    see: &["docs/formats/map/map-builder.md"],
};

#[derive(Debug, PartialEq)]
struct Args {
    source: PathBuf,
    script: String,
    out: PathBuf,
    force: bool,
}

fn parse(args: &[String]) -> Result<Args> {
    let (mut pos, mut out, mut force) = (Vec::new(), None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(it.next().context("--out needs a path")?)),
            "--force" => force = true,
            a if a.starts_with('-') && a != "-" => return Err(HELP.unknown(a)),
            _ => pos.push(a.clone()),
        }
    }
    let [source, script] = <[String; 2]>::try_from(pos)
        .map_err(|_| HELP.error("expected a SOURCE.map and a SCRIPT.json"))?;
    Ok(Args {
        source: source.into(),
        script,
        out: out.ok_or_else(|| HELP.error("--out is required"))?,
        force,
    })
}

pub fn run(args: Vec<String>) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{}", HELP.render());
        return Ok(());
    }
    let a = parse(&args)?;
    let text = if a.script == "-" {
        std::io::read_to_string(std::io::stdin())?
    } else {
        std::fs::read_to_string(&a.script).with_context(|| format!("reading {}", a.script))?
    };
    let script: scenario_edit::script::Script =
        serde_json::from_str(&text).with_context(|| format!("{}: not an edit script", a.script))?;
    if a.out.exists() && !a.force {
        bail!("{} exists (--force replaces it)", a.out.display());
    }
    if a.out.canonicalize().ok() == a.source.canonicalize().ok() && a.out.exists() {
        bail!("--out is the source; write a new map");
    }
    let report = scenario_edit::script::build(&a.source, &script, &a.out)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }

    use super::*;

    fn w(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn arguments() {
        assert_eq!(
            parse(&w("a.map edits.json --out b.map")).unwrap(),
            Args {
                source: "a.map".into(),
                script: "edits.json".into(),
                out: "b.map".into(),
                force: false
            }
        );
        assert!(parse(&w("a.map - --out b.map --force")).unwrap().force);
        for bad in ["a.map edits.json", "a.map --out b.map", "a b c --out d"] {
            assert!(parse(&w(bad)).is_err(), "{bad}");
        }
    }
}
