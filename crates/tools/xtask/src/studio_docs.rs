//! `cargo xtask studio-docs`: ick's docs on GitHub, written from the guide
//! inside ick and from its feature list.
//!
//! ```text
//! cargo xtask studio-docs            write docs/apps/studio/README.md and docs/apps/studio/guide/
//! cargo xtask studio-docs --check    exit 1 if a page is out of date
//! ```
//!
//! The words are in `crates/apps/studio/assets/guide/`: a page of the guide is
//! `<page>.md` there, and the home page's table is `features.toml`. Everything
//! else is read from Studio's own source ([`source`]): the order of the pages,
//! the keys, the menus, the pages of the window and the API's methods. A
//! feature that names a key, a menu item, a page or a method that there is not
//! is an error, and so is a page or a place for keys that no feature names
//! (docs/apps/studio/design/guide.md, "On GitHub").

mod features;
mod guide;
mod source;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

const USAGE: &str = "\
cargo xtask studio-docs [--check]

  (none)   write docs/apps/studio/README.md and docs/apps/studio/guide/ from
           crates/apps/studio/assets/guide/
  --check  write nothing, exit 1 if a page is out of date
";

const HOME: &str = "docs/apps/studio/README.md";
const GUIDE: &str = "docs/apps/studio/guide";
/// What stands at the top of each written page. docs-check leaves the length
/// of a page that has it alone.
pub const MARK: &str = "<!-- Written by `cargo xtask studio-docs`";

/// The pages, by their paths from the repository's root.
fn pages(root: &Path) -> Result<BTreeMap<String, String>> {
    let studio = source::Studio::read(root)?;
    let list = features::read(root)?;
    let wrong = features::wrong(&list, &studio);
    if !wrong.is_empty() {
        bail!("{}:\n  {}", features::FILE, wrong.join("\n  "));
    }
    let texts = guide::read(root, &studio)?;
    let mut out = BTreeMap::new();
    out.insert(HOME.to_owned(), features::home(&list, &studio, &texts));
    for (name, text) in guide::written(&studio, &texts) {
        out.insert(format!("{GUIDE}/{name}.md"), text);
    }
    Ok(out)
}

/// The pages in the guide's folder that nothing writes any more.
fn left_over(root: &Path, pages: &BTreeMap<String, String>) -> Result<Vec<String>> {
    let folder = root.join(GUIDE);
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&folder).with_context(|| format!("reading {GUIDE}"))? {
        let path = format!("{GUIDE}/{}", entry?.file_name().to_string_lossy());
        if path.ends_with(".md") && !pages.contains_key(&path) {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// Runs `studio-docs <args>` from the repository `root`; the exit code.
pub fn run(root: &Path, args: &[String]) -> Result<i32> {
    let check = match args {
        [] => false,
        [one] if one == "--check" => true,
        _ => {
            eprint!("{USAGE}");
            return Ok(1);
        }
    };
    let pages = pages(root)?;
    let extra = left_over(root, &pages)?;
    let mut stale = Vec::new();
    for (path, text) in &pages {
        if fs::read_to_string(root.join(path)).is_ok_and(|there| there == *text) {
            continue;
        }
        stale.push(path);
        if !check {
            fs::create_dir_all(root.join(GUIDE))?;
            fs::write(root.join(path), text).with_context(|| format!("writing {path}"))?;
        }
    }
    if check {
        for path in &stale {
            eprintln!("{path}: out of date; run `cargo xtask studio-docs`");
        }
        for path in &extra {
            eprintln!("{path}: no page of the guide; run `cargo xtask studio-docs`");
        }
        return Ok(i32::from(!stale.is_empty() || !extra.is_empty()));
    }
    for path in &extra {
        fs::remove_file(root.join(path)).with_context(|| format!("deleting {path}"))?;
    }
    println!("studio-docs: {} pages, {} written, {} deleted", pages.len(), stale.len(), extra.len());
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> &'static Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.."))
    }

    /// Every feature names keys, menu items, pages and methods there are, and
    /// every page and every place for keys has a feature.
    #[test]
    fn the_features_are_those_of_the_source() {
        let studio = source::Studio::read(root()).unwrap();
        let list = features::read(root()).unwrap();
        let wrong = features::wrong(&list, &studio);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// What `--check` asks in CI.
    #[test]
    fn the_pages_are_up_to_date() {
        assert_eq!(run(root(), &["--check".to_owned()]).unwrap(), 0);
    }
}
