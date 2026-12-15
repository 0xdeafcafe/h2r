//! `h2 import evolved` installs the E10 stand-in in the selected tag store.

use anyhow::Result;
use cli_help::Help;

static IMPORT_HELP: Help = Help {
    name: "h2 import evolved",
    usage: &["h2 import evolved [e10] [--data DIR]"],
    summary: "Install the Campaign Evolved E10 stand-in in the tag store.",
    commands: &[],
    options: &[
        (
            "--data DIR",
            "the data root (default: the data root of h2 play)",
        ),
        ("-h, --help", "show this help"),
    ],
    sections: &[],
    examples: &["h2 import evolved e10"],
    see: &["docs/games/evolved/import.md"],
};

pub(super) fn import(args: &[String]) -> Result<()> {
    let mut args = args.iter();
    let mut data = None;
    let mut level_given = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => IMPORT_HELP.exit(),
            "--data" => {
                let path = args
                    .next()
                    .filter(|value| !value.starts_with("--"))
                    .ok_or_else(|| IMPORT_HELP.error("--data needs a folder"))?;
                data = Some(std::path::PathBuf::from(path));
            }
            "e10" if !level_given => level_given = true,
            other => return Err(IMPORT_HELP.unknown(other)),
        }
    }
    let data = data.unwrap_or_else(content::store::default_data_root);
    let store = content::store::tags_root(&data);
    let report = evolved_import::import_e10(&store, &evolved_import::e10_stand_in())
        .map_err(anyhow::Error::msg)?;
    let count = boot::finish_stamp::refresh_levels(&data, boot::store_status::build_levels_index)
        .map_err(anyhow::Error::msg)?;
    println!(
        "Installed evolved/e10 stand-in ({} BSPs, {} triangles, {} collision surfaces)",
        report.bsps, report.triangles, report.collision_surfaces,
    );
    println!("Rebuilt the store levels index ({count} tags)");
    Ok(())
}
