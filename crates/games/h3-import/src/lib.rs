//! Convert a Halo 3 disc to shared scenario, tag and material stores.
//! Hosts supply an independently seekable disc reader and the data root.
//!
//! A change here or in a converter it uses runs `cargo xtask import-check
//! --game halo3` before any ick build
//! (docs/tools/import-check/import-check.md).

pub use h1_import::disc::DiscRef;

// The tag definitions for this crate's tests, and the games a sandbox
// file names by their keys (`workspace::sandbox::Game`), as boot registers
// them.
#[cfg(test)]
fn install_for_tests(files: tags::defs::Files) {
    tags::defs::install(files);
    h2_game::register();
    h1_game::register();
    h3_game::register();
}
#[cfg(test)]
tag_defs_data::install_for_tests!(crate::install_for_tests);

#[cfg(test)]
fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap()
        .to_owned()
}

#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;

pub mod h3_store_bsp_dirs;
pub mod h3_store_console;
mod h3_store_earlier;
pub mod h3_store_glyphs;
pub mod h3_store_hud;
pub mod h3_store_import;
pub mod h3_store_info;
pub mod h3_store_level;
pub mod h3_store_maps;
pub mod h3_store_losses;
pub mod h3_store_packs;
pub mod h3_store_parts;
mod h3_store_plants;
mod h3_store_props;
mod h3_store_memo;
pub mod h3_store_strings;
