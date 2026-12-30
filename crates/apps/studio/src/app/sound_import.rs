//! `import.sound`: a WAV file as a `sound` item of a local package
//! (docs/apps/studio/studio-redesign.md, "The sound editor"). The file is copied into the
//! package unchanged; the package's build resamples it, encodes it as Xbox
//! ADPCM and writes the `snd!` and its gestalt rows. The check and the item
//! are `workspace::importer::WavImporter`, the one importer signature that
//! `h2 tags import` calls too.

use std::path::Path;

use ::workspace::importer::{Importer, Options, WavImporter};
use serde_json::Value;

use super::assets::CopyRefusal;
pub(super) use super::into_package::{import_bytes, refusal};
pub(crate) use super::into_package::package_dir;

pub(super) use ::workspace::importer::file_stem;

/// Run `importer` on the file and write it into the local package
/// `package`; the answer is what the build will write, with the item and
/// the directory.
pub(super) fn import_with(
    importer: &dyn Importer,
    data_root: &Path,
    file: &Path,
    package: &str,
    options: &Options,
) -> Result<Value, CopyRefusal> {
    // A package that cannot take it is said before the file is read.
    package_dir(data_root, package)?;
    let bytes = std::fs::read(file)
        .map_err(|e| CopyRefusal::Failed(format!("{}: {e}", file.display())))?;
    import_bytes(importer, data_root, file, &bytes, package, options)
}

/// Add the WAV at `file` to the local package `package` as a `sound` item
/// that writes the `snd!` `tag` (in the package's own folder), in `class` (a name or number; the
/// default class when `None`).
pub fn import_sound(
    data_root: &Path,
    file: &Path,
    package: &str,
    tag: &str,
    class: Option<&str>,
) -> Result<Value, CopyRefusal> {
    let options = Options {
        tag: tag.to_owned(),
        class: class.map(str::to_owned),
    };
    import_with(&WavImporter, data_root, file, package, &options)
}

/// [`import_sound`] at the path of a sound the game has, which it is to be
/// heard in place of.
pub(super) fn import_sound_over(data_root: &Path, file: &Path, package: &str, tag: &str, class: Option<&str>) -> Result<Value, CopyRefusal> {
    let options = Options { tag: tag.to_owned(), class: class.map(str::to_owned) };
    package_dir(data_root, package)?;
    let bytes = std::fs::read(file).map_err(|e| CopyRefusal::Failed(format!("{}: {e}", file.display())))?;
    super::into_package::import_as_named(&WavImporter, data_root, file, &bytes, package, &options)
}
