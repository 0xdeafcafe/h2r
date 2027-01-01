//! Imports Halo 3 levels as `h2 import halo3 --force` does, without building
//! the game: for trying a change to the importer.
//!
//! ```text
//! cargo run --profile dock -p h3-import --example import_level -- disc/halo3.iso <data folder> <content folder> 040_voi ...
//! ```

use std::path::{Path, PathBuf};

use h3_import::DiscRef;
use h3_import::h3_store_import::{Request, import};

fn main() -> Result<(), String> {
    tags::defs::install(tag_defs_data::FILES);
    h2_game::register();
    h1_game::register();
    h3_game::register();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [iso, data, content, maps @ ..] = args.as_slice() else {
        return Err("import_level DISC DATA CONTENT LEVEL...".into());
    };
    let request = Request {
        iso: &DiscRef::Path(PathBuf::from(iso)),
        data: Path::new(data),
        maps,
        content: Path::new(content),
        force: true,
        dry_run: false,
        verbose: false,
        loose: &[],
    };
    import(&request, &mut |line| println!("{line}")).map(|_| ()).map_err(|e| format!("{e:#}"))
}
