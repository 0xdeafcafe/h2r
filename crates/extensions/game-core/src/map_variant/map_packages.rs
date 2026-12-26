//! The map variants the packages under `<data>/maps` carry as content
//! packs (docs/formats/content/maps.md, "Map variants in a package").
//!
//! A `[[pack]]` is a map variant of its package's base: the same
//! `.h2mapvariant` document a player saves in Forge. [`read`] checks each
//! against its manifest, and [`publish`] gives them to the map variant
//! store, which lists, loads and builds them as it does a saved one. One
//! that cannot be used is listed there with why. A package that only
//! carries variants is not a map of its own (`Manifest::only_packs`).
//!
//! The Mods screens ask [`trouble`] why a downloaded one cannot be used.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use content::{MapId, Package, ResolveError, manifest::Layer};
use content_hash::Sha256;
use forge::files::variants::{self, MapPackages, Packaged, Problem, Refused};
use forge_doc::{ForgeDoc, Limits, MAX_DOC_BYTES};

/// The content packs of the installed map packages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    /// What the map variant store lists.
    pub store: MapPackages,
    /// Each package's own, by its id.
    by_package: BTreeMap<MapId, MapPackages>,
}

impl Scan {
    /// How many can be listed as map variants of their base.
    pub fn len(&self) -> usize {
        self.store.variants.len()
    }
    pub fn is_empty(&self) -> bool {
        self.store.variants.is_empty() && self.store.refused.is_empty()
    }

    /// Why a variant of the package `id` cannot be used on this machine;
    /// `None` when each can, or the package carries none. `installed` gives
    /// the SHA-256 of this machine's map of a name.
    pub fn trouble(&self, id: &MapId, installed: impl Fn(&str) -> Option<Sha256>) -> Option<String> {
        let packs = self.by_package.get(id)?;
        if let Some(r) = packs.refused.first() {
            return Some(r.sentence.clone());
        }
        packs
            .variants
            .iter()
            .find_map(|v| v.problem(installed(&v.doc.base.map).as_ref()))
            .map(|(_, sentence)| sentence)
    }
}

/// Reads and checks the content packs of `packages`.
pub fn read(packages: &[Package]) -> Scan {
    let mut out = Scan::default();
    let mut handles = HashSet::new();
    for p in packages {
        let mut own = MapPackages::default();
        for layer in &p.manifest.packs {
            let stem = stem_of(&layer.file);
            let file = variants::map_package_handle(p.dir_name(), stem);
            let read = if handles.insert(file.clone()) {
                document(p, layer, stem)
            } else {
                Err((
                    stem.to_owned(),
                    Problem::Unreadable,
                    format!("{stem} has the same file name as another variant of its package."),
                ))
            };
            match read {
                Ok(doc) => own.variants.push(Packaged {
                    package: p.dir_name().to_owned(),
                    file,
                    doc,
                }),
                Err((name, problem, sentence)) => own.refused.push(Refused {
                    map: p.manifest.base.map.clone(),
                    file,
                    name,
                    problem,
                    sentence,
                }),
            }
        }
        if own != MapPackages::default() {
            out.store.variants.extend(own.variants.iter().cloned());
            out.store.refused.extend(own.refused.iter().cloned());
            out.by_package.insert(p.id, own);
        }
    }
    out
}

fn stem_of(file: &str) -> &str {
    Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or(file)
}

/// The document of `layer`, when it is a map variant of the package's base;
/// else its name, the problem and the sentence.
fn document(p: &Package, layer: &Layer, stem: &str) -> Result<ForgeDoc, (String, Problem, String)> {
    let base = &p.manifest.base;
    let refuse = |name: &str, problem: Problem, sentence: String| Err((name.to_owned(), problem, sentence));
    let bytes = match p.pack_bytes(layer, MAX_DOC_BYTES) {
        Ok(bytes) => bytes,
        Err(e) => {
            logging::warn!(target: "map_variants", "{}: {e}", p.dir_name());
            let sentence = match e {
                ResolveError::Hash { .. } => format!("{stem} is not the file its package names."),
                _ => Problem::Unreadable.sentence(stem, &base.map),
            };
            return refuse(stem, Problem::Unreadable, sentence);
        }
    };
    let doc = match ForgeDoc::from_bytes(&bytes, &Limits::default()) {
        Ok(doc) => doc,
        Err(e) => {
            logging::warn!(target: "map_variants", "{}: {}: {e}", p.dir_name(), layer.file);
            return match e {
                forge_doc::Refusal::Format(_) => {
                    refuse(stem, Problem::Format, Problem::Format.sentence(stem, &base.map))
                }
                _ => refuse(stem, Problem::Unreadable, format!("{stem} is not a map variant.")),
            };
        }
    };
    let title = doc.title.as_str();
    if p.manifest.changes_map() {
        return refuse(
            title,
            Problem::BaseHash,
            format!("{title} is a variant of {}, which its package changes.", base.map),
        );
    }
    if !doc.base.map.eq_ignore_ascii_case(&base.map) {
        return refuse(
            title,
            Problem::BaseHash,
            format!("{title} was made for {}, not {}.", doc.base.map, base.map),
        );
    }
    if base.sha256 != Some(doc.base.sha256) {
        return refuse(title, Problem::BaseHash, Problem::BaseHash.sentence(title, &base.map));
    }
    match doc.check_variant() {
        Ok(()) => Ok(doc),
        Err(forge_doc::Refusal::Tier) => refuse(title, Problem::Tier, Problem::Tier.sentence(title, &base.map)),
        Err(e) => refuse(stem, Problem::Unreadable, format!("{stem} has a name no map variant can have: {e}.")),
    }
}

static SCAN: Mutex<Option<Scan>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, Option<Scan>> {
    SCAN.lock().unwrap_or_else(|e| e.into_inner())
}

/// Gives the store the packs read, in place of the last ones.
pub fn publish(scan: Scan) {
    for r in &scan.store.refused {
        logging::warn!(target: "map_variants", "{}: {}", r.file, r.sentence);
    }
    variants::install_map_packages(scan.store.clone());
    *lock() = Some(scan);
}

/// Why a variant of the installed map package `id` cannot be used here
/// ([`Scan::trouble`]). It may hash the base map and wait for a variant
/// being built, so not on the game's thread.
pub fn trouble(id: &MapId) -> Option<String> {
    let scan = lock().clone()?;
    scan.trouble(id, super::read_installed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use content::Library;

    struct Temp(std::path::PathBuf);
    impl Temp {
        fn new(tag: &str) -> Self {
            let p = std::env::temp_dir().join(format!("h2-map-packs-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn disc() -> Sha256 {
        Sha256::of(b"an invented lockout")
    }

    fn doc(title: &str, map: &str, base: Sha256) -> ForgeDoc {
        ForgeDoc {
            format: forge_doc::FORMAT,
            builder: forge_doc::BuilderVersions::CURRENT,
            base: forge_doc::MapRef {
                map: map.into(),
                sha256: base,
            },
            sources: vec![],
            title: title.into(),
            author: "Editor".into(),
            description: String::new(),
            recipes: vec![],
            imports: vec![],
            ops: vec![],
            waves: None,
            expect: None,
        }
    }

    fn json(d: &ForgeDoc) -> Vec<u8> {
        d.canonical_json().unwrap().into_bytes()
    }

    /// Writes the package `dir` of lockout with `packs`, and `patch` as a
    /// file layer when given.
    fn package(maps: &Path, dir: &str, packs: &[(&str, &[u8])], patch: Option<&[u8]>) {
        let d = maps.join(dir);
        std::fs::create_dir_all(&d).unwrap();
        let mut m = content::Manifest::retail("lockout", disc());
        m.package.name = format!("{dir} name");
        let layer = |file: &str, bytes: &[u8]| {
            std::fs::write(d.join(file), bytes).unwrap();
            Layer {
                file: file.into(),
                sha256: Sha256::of(bytes),
            }
        };
        m.packs = packs.iter().map(|(f, b)| layer(f, b)).collect();
        m.patches = patch.iter().map(|b| layer("fix.ips", b)).collect();
        std::fs::write(d.join(content::manifest::MANIFEST_FILE), m.to_toml()).unwrap();
    }

    fn scan(maps: &Path) -> Scan {
        read(Library::open(maps).packages())
    }

    #[test]
    fn a_map_packages_variants_are_the_stores() {
        let t = Temp::new("good");
        let castle = doc("Castle", "lockout", disc());
        package(&t.0, "my castle", &[("castle.h2mapvariant", &json(&castle))], None);
        let s = scan(&t.0);
        assert_eq!((s.len(), s.store.refused.len()), (1, 0));
        assert_eq!(s.store.variants[0].file, "map:my_castle.castle");
        // Listed and loaded as a saved one is.
        let listed = variants::list_with(&t.0, "lockout", Some(&disc()), &s.store.variants).unwrap();
        assert_eq!((listed.len(), listed[0].name.as_str(), listed[0].problem), (1, "Castle", None));
        let got = variants::load_with(&t.0, "lockout", &listed[0].file, Some(&disc()), &s.store.variants);
        assert_eq!(got.unwrap(), castle);
    }

    #[test]
    fn a_pack_that_is_no_variant_of_its_base_says_why() {
        let t = Temp::new("bad");
        let other = Sha256::of(b"another lockout");
        package(
            &t.0,
            "p",
            &[
                ("a.h2mapvariant", &json(&doc("Moved", "midship", disc()))),
                ("b.h2mapvariant", &json(&doc("Older", "lockout", other))),
                ("c.h2mapvariant", b"{"),
                ("d.h2mapvariant", &json(&doc("Changed", "lockout", disc()))),
            ],
            None,
        );
        std::fs::write(t.0.join("p/d.h2mapvariant"), b"something else").unwrap();
        let s = scan(&t.0);
        assert!(s.store.variants.is_empty());
        let why: Vec<_> = s.store.refused.iter().map(|r| (r.problem, r.sentence.as_str())).collect();
        assert_eq!(
            why,
            [
                (Problem::BaseHash, "Moved was made for midship, not lockout."),
                (Problem::BaseHash, "Older was made for another version of lockout."),
                (Problem::Unreadable, "c is not a map variant."),
                (Problem::Unreadable, "d is not the file its package names."),
            ]
        );
        let row = s.store.refused[0].listed();
        assert_eq!((row.name.as_str(), row.problem), ("Moved", Some(Problem::BaseHash)));
        assert!(row.source.loads(), "the lobby's picker lists it, with its sentence");
    }

    /// The variant builds from the disc's map, so one beside a patch of
    /// that map would lose the patch.
    #[test]
    fn a_variant_of_a_map_its_package_patches_is_refused() {
        let t = Temp::new("patched");
        package(
            &t.0,
            "p",
            &[("castle.h2mapvariant", &json(&doc("Castle", "lockout", disc())))],
            Some(b"PATCHEOF"),
        );
        let s = scan(&t.0);
        assert_eq!(s.store.refused[0].sentence, "Castle is a variant of lockout, which its package changes.");
    }

    #[test]
    fn the_mods_screen_learns_why_a_package_cannot_be_used() {
        let t = Temp::new("trouble");
        package(&t.0, "p", &[("castle.h2mapvariant", &json(&doc("Castle", "lockout", disc())))], None);
        let s = scan(&t.0);
        let id = Library::open(&t.0).packages()[0].id;
        assert_eq!(s.trouble(&id, |_| Some(disc())), None);
        assert_eq!(
            s.trouble(&id, |_| None).as_deref(),
            Some("Castle needs lockout, which is not installed.")
        );
        assert_eq!(
            s.trouble(&id, |_| Some(Sha256::of(b"mine"))).as_deref(),
            Some("Castle was made for another version of lockout.")
        );
        let unknown = content::Manifest::retail("midship", disc()).map_id();
        assert_eq!(s.trouble(&unknown, |_| None), None, "not a package with variants");
    }
}
