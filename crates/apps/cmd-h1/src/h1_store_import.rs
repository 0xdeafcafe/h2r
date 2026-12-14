//! `h2 import halo1` into the tag store: the CLI over `h1-import`
//! (docs/games/h1/asset-store.md, "Import CLI"), and `h2 h1 store
//! status|errors`. The import itself, shared with the browser, is
//! `h1_import::import`; everything it exports answers here too.

use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use cli_help::Help;
use h1_store::Store;

pub use h1_import::import::*;

/// [`h1_import::import::import`], with the Halo 1 disc recorded as a
/// read-only input of the process (`safe_out::protect`) first.
pub fn import(
    r: &Request,
    say_out: &mut dyn FnMut(String),
) -> Result<Summary> {
    if let Some(p) = r.iso.filter(|p| p.is_file()) {
        crate::safe_out::protect(p);
    }
    h1_import::import::import(r, say_out)
}

pub static STORE_HELP: Help = Help {
    name: "h2 h1 store",
    usage: &["h2 h1 store status|errors [--data DIR]"],
    summary: "Show what the tag store holds of Halo 1, and the conversion errors it recorded.",
    commands: &[
        ("status", "the sources imported, the levels listed, the keys per group, the variants and the errors"),
        ("errors", "each conversion error with its key, and each level not listed with the keys its closure reaches"),
    ],
    options: &[("--data <DIR>", "the data root holding the store (default: h2's)")],
    sections: &[],
    examples: &["h2 h1 store status", "h2 h1 store errors"],
    see: &["docs/games/h1/asset-store.md"],
};

/// `h2 h1 store <sub>`.
pub fn run_store(args: &[String]) -> Result<()> {
    let Some((sub, rest)) = args.split_first() else {
        return Err(STORE_HELP.error("expected `status` or `errors`"));
    };
    if sub == "-h" || sub == "--help" {
        STORE_HELP.exit();
    }
    if !matches!(sub.as_str(), "status" | "errors") {
        return Err(STORE_HELP.error(format!("unknown store command {sub}")));
    }
    let mut data = None;
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--data" => data = Some(PathBuf::from(it.next().context("--data needs a directory")?)),
            "-h" | "--help" => STORE_HELP.exit(),
            other => return Err(STORE_HELP.unknown(other)),
        }
    }
    let data = data.unwrap_or_else(content::store::default_data_root);
    let root = content::store::tags_root(&data);
    let store = Store::open(&root).map_err(|e| anyhow!("{}: {e}", root.display()))?;
    match sub.as_str() {
        "status" => print!("{}", status_text(&store)),
        _ => print!("{}", errors_text(&store)),
    }
    Ok(())
}

#[cfg(test)]
mod help_tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::STORE_HELP, &[]);
    }
}
