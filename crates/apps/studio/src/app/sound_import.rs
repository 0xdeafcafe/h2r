//! `import.sound`: a WAV file as a `sound` item of a local package
//! (docs/apps/studio/studio-redesign.md, "The sound editor"). The file is copied into the
//! package unchanged; the package's build resamples it, encodes it as Xbox
//! ADPCM and writes the `snd!` and its gestalt rows. The check and the item
//! are `workspace::importer::WavImporter`, the one importer signature that
//! `h2 tags import` calls too.

use std::path::Path;

use ::workspace::importer::{self, Importer, Options, WavImporter};
use serde_json::{Value, json};

use super::assets::{CopyRefusal, read_set};

pub(super) use ::workspace::importer::file_stem;

/// A refusal of the importer as the assets' kind of one.
pub(super) fn refusal(e: importer::ImportRefusal) -> CopyRefusal {
    match e {
        importer::ImportRefusal::Params(m) => CopyRefusal::Params(m),
        importer::ImportRefusal::Refused(m) => CopyRefusal::Refused(m),
        importer::ImportRefusal::Failed(m) => CopyRefusal::Failed(m),
    }
}

/// The directory of the local package `package`; a package that is built
/// in has none to write to.
pub(crate) fn package_dir(data_root: &Path, package: &str) -> Result<std::path::PathBuf, CopyRefusal> {
    use CopyRefusal::{Params, Refused};
    let set = read_set(data_root);
    set.listed
        .iter()
        .find(|l| l.id == package)
        .ok_or_else(|| Params(format!("no package {package:?}")))
        .and_then(|l| match &l.dir {
            Some(d) => Ok(std::path::PathBuf::from(d)),
            None => Err(Refused(format!(
                "package {package:?} is built in: import into a package under <data>/packages/"
            ))),
        })
}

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

/// As [`import_with`], with what the file `file` holds given.
pub(super) fn import_bytes(
    importer: &dyn Importer,
    data_root: &Path,
    file: &Path,
    bytes: &[u8],
    package: &str,
    options: &Options,
) -> Result<Value, CopyRefusal> {
    let dir = package_dir(data_root, package)?;
    let imported = importer.import(file, bytes, options).map_err(refusal)?;
    let item = importer::into_package(&dir, package, &imported).map_err(refusal)?;
    let mut out = imported.summary;
    if let Value::Object(map) = &mut out {
        map.insert("package".into(), json!(package));
        map.insert("source".into(), json!(imported.source));
        map.insert("item".into(), json!(item));
        map.insert("dir".into(), json!(dir.display().to_string()));
        if importer.name() == "wav" {
            map.insert("sidecar".into(), json!(imported.sidecar.map(|(p, _)| p)));
        }
    }
    Ok(out)
}

/// Add the WAV at `file` to the local package `package` as a `sound` item
/// that writes the `snd!` `tag`, in `class` (a name or number; the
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
