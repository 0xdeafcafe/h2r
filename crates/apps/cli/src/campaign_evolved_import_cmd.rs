//! `h2 import campaign-evolved` installs the E10 stand-in in the selected tag store.

use anyhow::Result;
use cli_help::Help;
use campaign_evolved_import::source::{read_e10, store_e10_scenario};
use std::path::PathBuf;

static IMPORT_HELP: Help = Help {
    name: "h2 import campaign-evolved",
    usage: &["h2 import campaign-evolved [e10] [--data DIR] [--container FILE --definitions DIR]"],
    summary: "Install Campaign Evolved E10 in the tag store.",
    commands: &[],
    options: &[
        (
            "--data DIR",
            "the data root (default: the data root of h2 play)",
        ),
        ("--container FILE", "E10's .utoc, with its .ucas beside it"),
        (
            "--definitions DIR",
            "tag definitions for the source scenario and structures",
        ),
        ("-h, --help", "show this help"),
    ],
    sections: &[],
    examples: &["h2 import campaign-evolved e10"],
    see: &["docs/games/campaign-evolved/import.md"],
};

pub(super) fn import(args: &[String]) -> Result<()> {
    let mut args = args.iter();
    let mut data = None;
    let mut container = None;
    let mut definitions = None;
    let mut level_given = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => IMPORT_HELP.exit(),
            "--data" | "--container" | "--definitions" => {
                let path = args
                    .next()
                    .filter(|value| !value.starts_with("--"))
                    .ok_or_else(|| IMPORT_HELP.error(format!("{arg} needs a path")))?;
                let slot = match arg.as_str() {
                    "--data" => &mut data,
                    "--container" => &mut container,
                    _ => &mut definitions,
                };
                *slot = Some(PathBuf::from(path));
            }
            "e10" if !level_given => level_given = true,
            other => return Err(IMPORT_HELP.unknown(other)),
        }
    }
    let data = data.unwrap_or_else(content::store::default_data_root);
    let store = content::store::tags_root(&data);
    let scenario = match (container, definitions) {
        (Some(container), Some(definitions)) => {
            Some(read_e10(&container, &definitions).map_err(anyhow::Error::msg)?)
        }
        (Some(_), None) => return Err(IMPORT_HELP.error("--container needs --definitions DIR")),
        (None, Some(_)) => return Err(IMPORT_HELP.error("--definitions needs --container FILE")),
        (None, None) => None,
    };
    let (report, geometry) = if let Some((source, geometry)) = &scenario {
        (
            campaign_evolved_import::import_e10_with_scenario(&store, geometry, source),
            "grey box",
        )
    } else {
        (
            campaign_evolved_import::import_e10(&store, &campaign_evolved_import::e10_stand_in()),
            "stand-in",
        )
    };
    let report = report.map_err(anyhow::Error::msg)?;
    let count = boot::finish_stamp::refresh_levels(&data, boot::store_status::build_levels_index)
        .map_err(anyhow::Error::msg)?;
    println!(
        "Installed campaign-evolved/e10 {geometry} ({} BSPs, {} triangles, {} collision surfaces)",
        report.bsps, report.triangles, report.collision_surfaces,
    );
    for (class, count) in &report.placements {
        println!(
            "{class}: {} placed ({} stand-ins), {} omitted",
            count.placed, count.substituted, count.omitted
        );
    }
    for (mapping, count) in &report.substitutions {
        println!("Substituted {count} {mapping}");
    }
    for (bsp, losses) in &report.geometry_losses {
        for loss in losses {
            println!("BSP {bsp}: {loss}");
        }
    }
    for (reason, count) in &report.losses {
        println!("Omitted {count} {reason}");
    }
    println!("Rebuilt the store levels index ({count} tags)");
    if let Some((scenario, _)) = scenario {
        store_e10_scenario(&store, &scenario).map_err(anyhow::Error::msg)?;
        println!(
            "Stored E10 source scenario ({} BSP references, {} starts, {} placements, {} volumes)",
            scenario.bsps.len(),
            scenario.starts.len(),
            scenario.placements.len(),
            scenario.volumes.len(),
        );
    }
    Ok(())
}
