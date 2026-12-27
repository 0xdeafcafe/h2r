//! The UI docs the game reads: `design.yaml`, `icons.yaml`, `links.yaml`, `parts.yaml`,
//! each `screens/<name>.yaml` and each `settings/<page>.yaml` of the `ui`
//! content package
//! (`content/ui/package.toml`, the `screens` and `settings` items;
//! docs/extensions/game/adding-ui.md, "Decisions").
//!
//! Nothing here is built into the crate. Boot installs the files of the
//! `ui` package it loaded (`boot::packages::read_set`), before anything
//! parses a screen; a tool or test that runs without boot installs the
//! checkout's through the same reader ([`install_checkout`]). A doc asked
//! for before either is a named panic ([`installed`]).
//!
//! The files are text; the parse is `super::DesignDoc` and
//! `super::ScreenDoc`, and a runtime edit swaps one in with
//! `super::reload`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

/// The `ui` package's docs, as the package holds them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiDocs {
    /// `design.yaml`.
    pub design: String,
    /// `icons.yaml`.
    pub icons: String,
    /// `links.yaml` ([`super::links`]).
    pub links: String,
    /// `parts.yaml` ([`crate::ui_kit::parts`]).
    pub parts: String,
    /// Each screen's name (the file stem) and its file's text, sorted by name.
    pub screens: Vec<(String, String)>,
    /// Each settings page's name and its file's text, sorted by name.
    pub pages: Vec<(String, String)>,
}

impl UiDocs {
    /// The docs from a package's files, by path in the package
    /// (`workspace::Loaded::files`): `design.yaml`, `screens/*.yaml`,
    /// `icons.yaml`, `links.yaml`, `parts.yaml`, `settings/*.yaml`. A file
    /// that is not UTF-8, or a package without one of the four that are no
    /// screen and no settings page, is an error naming it.
    pub fn from_files(files: &BTreeMap<String, Vec<u8>>) -> Result<Self, String> {
        let text = |path: &str, bytes: &[u8]| {
            std::str::from_utf8(bytes)
                .map(str::to_owned)
                .map_err(|e| format!("ui package {path}: not UTF-8: {e}"))
        };
        let under = |dir: &str| -> Result<Vec<(String, String)>, String> {
            let mut out = Vec::new();
            for (path, bytes) in files {
                let Some(file) = path.strip_prefix(dir).and_then(|p| p.strip_prefix('/')) else {
                    continue;
                };
                if let Some(name) = file.strip_suffix(".yaml").filter(|n| !n.contains('/')) {
                    out.push((name.to_owned(), text(path, bytes)?));
                }
            }
            Ok(out)
        };
        let one = |path: &str| {
            let bytes = files.get(path).ok_or_else(|| format!("the ui package has no {path}"))?;
            text(path, bytes)
        };
        Ok(Self {
            design: one("design.yaml")?,
            icons: one("icons.yaml")?,
            links: one("links.yaml")?,
            parts: one("parts.yaml")?,
            screens: under("screens")?,
            pages: under("settings")?,
        })
    }

    /// The docs of the checkout's `ui` package at `root` (`content/ui`):
    /// the files its `package.toml` names in its `screens` and `settings`
    /// items, read through [`UiDocs::from_files`].
    pub fn from_checkout(root: &Path) -> Result<Self, String> {
        let manifest_path = root.join("package.toml");
        let manifest = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
        let manifest: toml::Table =
            manifest.parse().map_err(|e| format!("{}: {e}", manifest_path.display()))?;
        let mut files = BTreeMap::new();
        let items = manifest.get("item").and_then(|i| i.as_array()).into_iter().flatten();
        for item in items {
            if !matches!(item.get("kind").and_then(|k| k.as_str()), Some("screens" | "settings")) {
                continue;
            }
            let inputs = item.get("inputs").and_then(|i| i.as_array()).into_iter().flatten();
            for path in item.get("source").into_iter().chain(inputs).filter_map(|p| p.as_str()) {
                let file = root.join(path);
                let bytes =
                    std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
                files.insert(path.to_owned(), bytes);
            }
        }
        Self::from_files(&files)
    }
}

static INSTALLED: OnceLock<UiDocs> = OnceLock::new();

/// Installs the docs the game reads. Once a process: a second install of
/// the same docs is fine, of different ones an error (a screen may already
/// have parsed the first).
pub fn install(docs: UiDocs) -> Result<(), String> {
    let first = INSTALLED.get_or_init(|| docs.clone());
    if *first == docs {
        Ok(())
    } else {
        Err("the ui docs are already installed, and differ".to_owned())
    }
}

/// Installs the checkout's `content/ui` docs, for a tool or test with no
/// boot: found from this crate's source path, else `content/ui` under the
/// working directory. Does nothing once docs are installed.
pub fn install_checkout() -> Result<(), String> {
    if INSTALLED.get().is_some() {
        return Ok(());
    }
    let beside_source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/ui");
    let root = if beside_source.join("package.toml").is_file() {
        beside_source
    } else {
        Path::new("content/ui").to_path_buf()
    };
    install(UiDocs::from_checkout(&root)?)
}

/// The installed docs. Panics, naming the cause, when none are: boot
/// installs the `ui` package's (`ui_kit::data::docs::install`), and a tool
/// without boot calls [`install_checkout`]. Game-core's own tests (and a
/// crate's with game-core's `testing` feature) read the checkout's on the
/// first ask.
pub fn installed() -> &'static UiDocs {
    if let Some(docs) = INSTALLED.get() {
        return docs;
    }
    #[cfg(any(test, feature = "testing"))]
    if let Err(e) = install_checkout() {
        panic!("{e}");
    }
    INSTALLED.get().unwrap_or_else(|| {
        panic!(
            "a UI doc was asked for before the `ui` package's docs were installed \
             (boot installs them in packages::read_set; a tool calls ui_kit::data::docs::install_checkout)"
        )
    })
}

/// Settings page `name`'s file (`more-options`, `graphics`), or a panic
/// naming it when the package has none.
pub fn page(name: &str) -> &'static str {
    installed()
        .pages
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, t)| t.as_str())
        .unwrap_or_else(|| panic!("the ui package has no settings/{name}.yaml"))
}

/// Every settings page, as name and text.
pub fn pages() -> Vec<(&'static str, &'static str)> {
    installed().pages.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checkout_reads_through_the_package_reader() {
        let docs = installed();
        assert!(docs.design.contains("components"));
        assert!(docs.screens.iter().any(|(n, _)| n == "coop"));
        assert_eq!(docs.pages.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["graphics", "more-options"]);
    }

    #[test]
    fn a_package_without_a_design_icons_links_or_parts_is_a_named_error() {
        let mut files = BTreeMap::from([("screens/a.yaml".to_owned(), b"x".to_vec())]);
        assert_eq!(UiDocs::from_files(&files).unwrap_err(), "the ui package has no design.yaml");
        files.insert("design.yaml".to_owned(), b"x".to_vec());
        assert_eq!(UiDocs::from_files(&files).unwrap_err(), "the ui package has no icons.yaml");
        files.insert("icons.yaml".to_owned(), b"x".to_vec());
        assert_eq!(UiDocs::from_files(&files).unwrap_err(), "the ui package has no links.yaml");
        files.insert("links.yaml".to_owned(), b"x".to_vec());
        assert_eq!(UiDocs::from_files(&files).unwrap_err(), "the ui package has no parts.yaml");
    }
}
