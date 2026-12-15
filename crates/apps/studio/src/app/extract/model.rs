//! Filled below.
use std::path::{Path, PathBuf};

use super::{Item, Options, Out};
use crate::app::App;

pub(super) fn plan(_app: &mut App, _item: &Item, _base: &Path, _o: &Options) -> Result<(Vec<PathBuf>, Vec<String>), String> {
    Err("not built".into())
}

pub(super) fn write(_app: &mut App, _item: &Item, _base: &Path, _o: &Options) -> Result<Vec<Out>, String> {
    Err("not built".into())
}
