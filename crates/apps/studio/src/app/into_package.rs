//! A file on its way into a local package: whether the package takes it, and
//! the item that is made of it. Every import goes through here
//! (`super::sound_import`, `super::own_picture`), in h2studio and in the
//! browser.

use std::path::Path;

use ::workspace::importer::{self, Importer, Options};
use serde_json::{Value, json};

use super::package_set::read_set;

/// Why a copy is refused.
#[derive(Debug)]
pub enum CopyRefusal {
    /// A parameter is wrong.
    Params(String),
    /// The package or the tag cannot take it.
    Refused(String),
    /// A file did not write.
    Failed(String),
}

/// A refusal of the importer as the assets' kind of one.
pub(crate) fn refusal(e: importer::ImportRefusal) -> CopyRefusal {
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

/// Runs `importer` on `bytes`, what the file `file` holds, and writes it into
/// the local package `package`; the answer is what the build will write, with
/// the item and the directory.
pub(crate) fn import_bytes(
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
