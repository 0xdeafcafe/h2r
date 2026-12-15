//! Filled below.
use std::path::{Path, PathBuf};

use super::{Item, Options, Out, StringsFormat, with_suffix};
use crate::app::App;

pub(super) fn plan_strings(base: &Path, o: &Options) -> Result<(Vec<PathBuf>, Vec<String>), String> {
    let ext = match o.strings { StringsFormat::Json => ".strings.json", StringsFormat::Csv => ".strings.csv" };
    Ok((vec![with_suffix(base, ext)], Vec::new()))
}

pub(super) fn plan_scenario(base: &Path) -> Result<(Vec<PathBuf>, Vec<String>), String> {
    Ok((vec![with_suffix(base, ".placements.json")], Vec::new()))
}

pub(super) fn write_strings(_app: &mut App, _item: &Item, _base: &Path, _o: &Options) -> Result<Vec<Out>, String> {
    Err("not built".into())
}

pub(super) fn write_scenario(_app: &mut App, _item: &Item, _base: &Path) -> Result<Vec<Out>, String> {
    Err("not built".into())
}
