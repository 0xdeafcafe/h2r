//! One level's building pieces and structures, made ready by `level_read`.

use std::path::Path;

use editor_core::MapSource;
pub(super) use level_read::ready::{Prepared, levels, prepare, prepare_pack};

/// Whether `level` is ready in `dir`.
pub(super) fn is_ready(source: &MapSource, level: &str, dir: &Path) -> bool {
    level_read::ready::Shelf::new(source, &[level.to_owned()], dir).has(level)
}
