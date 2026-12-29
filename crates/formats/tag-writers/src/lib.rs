//! Write map tags and place stored assets without reading a source game's data.
//! Importers and map builds share the output layouts and the per-map indices.
#![forbid(unsafe_code)]

pub mod bsp_physics;
pub mod instances;
pub mod locales;
pub mod sky;
pub mod sounds;

#[cfg(test)]
tag_defs_data::install_for_tests!();

#[cfg(test)]
mod tests;
