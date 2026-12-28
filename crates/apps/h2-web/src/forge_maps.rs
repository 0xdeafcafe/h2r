//! A Forge map built over the visitor's disc for the game in the browser
//! (docs/apps/web-runtime/web-forge.md, "The build"): what the lobby asks
//! (`web_runtime::forge`), done in a worker of the page's while the game goes
//! on. The build is the desktop's, `forge_build::build_in`.

use std::path::Path;

use content::manifest::MANIFEST_FILE;
use content_hash::Sha256;
use forge_doc::{ForgeDoc, Limits};
use scenario_edit::MapSource;
use serde::{Deserialize, Serialize};

use crate::firefight_maps::{self, Made};

/// What the lobby asks.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Ask {
    /// The SHA-256 of the disc's map of that name.
    Hash { map: String },
    /// The package of `document`, whose id is `id`.
    Build { id: String, document: String },
    /// The built-in Firefight kits of `maps` ([`firefight_maps`]).
    Kits { maps: Vec<String> },
}

/// One file of the built package. Their bytes come one after another.
#[derive(Debug, PartialEq, Serialize)]
pub struct Part {
    pub name: String,
    pub len: usize,
}

/// What the lobby hears.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Answer {
    Hash { map: String, hash: Option<String> },
    Built { id: String, files: Vec<Part> },
    /// The kits made, and a line for each that was not.
    Kits { kits: Vec<firefight_maps::Kit>, failures: Vec<String> },
    Failed { id: String, code: &'static str, sentence: String },
}

/// Does `ask` over the maps in the folder `maps`, with the tag tree at `tree`,
/// and answers with the bytes of the package's files. `says` hears what is
/// under way.
pub fn run(ask: Ask, maps: &Path, tree: &Path, says: impl Fn(&str, usize, usize)) -> (Answer, Vec<u8>) {
    match ask {
        Ask::Hash { map } => {
            says("Reading the map", 0, 1);
            let hash = find(maps, &map).and_then(|map| hostfs::read(map).ok()).map(|bytes| Sha256::of(&bytes).to_string());
            (Answer::Hash { map, hash }, Vec::new())
        }
        Ask::Build { id, document } => match build(&id, &document, maps, tree, says) {
            Ok((files, bytes)) => (Answer::Built { id, files }, bytes),
            Err((code, sentence)) => (Answer::Failed { id, code, sentence }, Vec::new()),
        },
        Ask::Kits { maps: wanted } => {
            let Made { kits, failures, bytes } = firefight_maps::run(&wanted, maps, Path::new("/kits"), &says);
            (Answer::Kits { kits, failures }, bytes)
        }
    }
}

/// The disc's map called `name`, whose file's name may be in other letters.
pub(crate) fn find(maps: &Path, name: &str) -> Option<std::path::PathBuf> {
    let file = format!("{name}.map");
    hostfs::read_dir(maps).ok()?.flatten()
        .find(|entry| entry.file_name().to_string_lossy().eq_ignore_ascii_case(&file))
        .map(|entry| entry.path())
}

type Refused = (&'static str, String);

fn build(id: &str, document: &str, maps: &Path, tree: &Path, says: impl Fn(&str, usize, usize)) -> Result<(Vec<Part>, Vec<u8>), Refused> {
    let doc = ForgeDoc::from_bytes(document.as_bytes(), &Limits::default())
        .map_err(|e| ("variant_build", format!("The map does not read: {e}")))?;
    says("Reading the map", 0, 3);
    let built = forge_build::build_in(&doc, tree, |name| {
        if name.eq_ignore_ascii_case(&doc.base.map) {
            says("Adding the pieces", 1, 3);
        }
        find(maps, name).map(MapSource::file)
    }).map_err(|e| refused(&doc.title, &e))?;
    let manifest = built.manifest();
    if manifest.map_id().to_string() != id {
        return Err(("variant_expect", format!("{} did not build to the map the lobby asked for.", doc.title)));
    }
    says("Handing it to the game", 2, 3);
    // Written as the desktop writes it, so the two packages are the same.
    let out = Path::new("/built");
    let dir = built.write_package(out).map_err(|e| refused(&doc.title, &e))?;
    let layer = &manifest.forge[0];
    let mut files = Vec::new();
    let mut bytes = Vec::new();
    for name in [MANIFEST_FILE, &layer.document_file, &layer.file] {
        let one = hostfs::read(dir.join(name)).map_err(|e| ("variant_build", format!("{name}: {e}")))?;
        files.push(Part { name: name.to_owned(), len: one.len() });
        bytes.extend_from_slice(&one);
    }
    Ok((files, bytes))
}

/// The table's refusal a build error is
/// (docs/extensions/forge/forge-map-variants.md, "Rules and limits"), as the
/// desktop's `boot::forge_maps::refusal_of` says it.
fn refused(title: &str, e: &forge_build::Error) -> Refused {
    use forge_build::Error as E;
    match e {
        E::ExpectedMapId { .. } => ("variant_expect", format!("{title} did not build to the map its author saved.")),
        E::Print { block, index } => ("variant_print", format!("{title} does not match this map ({} {index}).", block.name())),
        E::MissingMap(map) => ("variant_base_missing", format!("{title} needs {map}, which is not on this disc.")),
        E::BaseHash { map, .. } => ("variant_base_hash", format!("{title} was made for another version of {map}.")),
        e => ("variant_build", format!("{title} could not be built: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet(_: &str, _: usize, _: usize) {}

    fn ask(text: &str) -> Ask {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_map_is_hashed_by_its_name_in_any_letters() {
        let maps = tempfile::tempdir().unwrap();
        std::fs::write(maps.path().join("Lockout.map"), b"a map").unwrap();
        let (got, bytes) = run(ask(r#"{"kind":"hash","map":"lockout"}"#), maps.path(), maps.path(), quiet);
        assert_eq!(got, Answer::Hash { map: "lockout".into(), hash: Some(Sha256::of(b"a map").to_string()) });
        assert!(bytes.is_empty());
        let (none, _) = run(ask(r#"{"kind":"hash","map":"turf"}"#), maps.path(), maps.path(), quiet);
        assert_eq!(serde_json::to_string(&none).unwrap(), r#"{"kind":"hash","map":"turf","hash":null}"#);
    }

    #[test]
    fn a_document_that_does_not_read_fails_by_name() {
        let maps = tempfile::tempdir().unwrap();
        let (got, _) = run(ask(r#"{"kind":"build","id":"ab","document":"{"}"#), maps.path(), maps.path(), quiet);
        let Answer::Failed { id, code, sentence } = got else { panic!("{got:?}") };
        assert_eq!((id.as_str(), code), ("ab", "variant_build"));
        assert!(sentence.starts_with("The map does not read"), "{sentence}");
    }

    #[test]
    fn a_build_error_is_the_tables_refusal() {
        let (code, sentence) = refused("Castle", &forge_build::Error::MissingMap("lockout".into()));
        assert_eq!((code, sentence.as_str()), ("variant_base_missing", "Castle needs lockout, which is not on this disc."));
        assert_eq!(refused("Castle", &forge_build::Error::BaseType("lockout".into())).0, "variant_build");
    }
}
