//! `$OUT_DIR/packages_baked.rs`: every package under `content/` (a folder
//! with a `package.toml`), each file `include_bytes!`d by its path in the
//! package, so the game carries our packages with no file read
//! (`boot::packages`, docs/apps/studio/studio-redesign.md, "The model").
//!
//! Every build bakes except a native cargo `dev` or `play` build, the edit
//! loop on this machine. That writes an empty `BAKED` and `LOOSE`, the checkout's `content/` path, which the
//! game reads at start through the same loader, and emits no
//! `rerun-if-changed` for content, so a content edit rebuilds no Rust
//! (docs/dev/build-speed.md, "Loose content"). The profile is the name of
//! the folder under `target/` that holds `$OUT_DIR` (`PROFILE` says only
//! `release` or `debug`, and `play` inherits `release`). A cross build
//! (`TARGET` != `HOST`: Apple devices, the Linux host), a Buck build (no
//! cargo `OUT_DIR` shape) and `release` all bake, since the device has no
//! checkout; `H2_BAKE_CONTENT=1` bakes in any profile.

use std::path::{Path, PathBuf};

fn files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        let hidden = p
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.'));
        if hidden {
            continue;
        }
        if p.is_dir() {
            files(root, &p, out);
        } else {
            let rel = p
                .strip_prefix(root)
                .expect("under the package")
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, p));
        }
    }
}

/// Whether this build bakes: anything but a native build whose `OUT_DIR`
/// profile folder (`target/<profile>/build/<crate>/out`) is `debug` or
/// `play`, or any build with `H2_BAKE_CONTENT` set to something but `0`.
fn bakes(out_dir: &Path) -> bool {
    println!("cargo:rerun-if-env-changed=H2_BAKE_CONTENT");
    if std::env::var("H2_BAKE_CONTENT").is_ok_and(|v| !v.is_empty() && v != "0") {
        return true;
    }
    if std::env::var("TARGET").ok() != std::env::var("HOST").ok() {
        return true;
    }
    let comps: Vec<_> = out_dir.components().collect();
    let Some(at) = comps.iter().rposition(|c| c.as_os_str() == "build") else {
        return true;
    };
    !(at > 0 && matches!(comps[at - 1].as_os_str().to_str(), Some("debug" | "play")))
}

fn main() {
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    if !bakes(&out_dir) {
        println!("cargo:rerun-if-changed=build.rs");
        let content = std::fs::canonicalize("../../../content")
            .unwrap_or_else(|e| panic!("the checkout's content/ folder: {e}"));
        let out = format!(
            "pub const BAKED: &[(&str, &[(&str, &[u8])])] = &[];\n\
             pub const LOOSE: Option<&str> = Some({:?});\n",
            content.display().to_string()
        );
        std::fs::write(out_dir.join("packages_baked.rs"), out).expect("packages_baked.rs");
        return;
    }
    let content = Path::new("../../../content");
    println!("cargo:rerun-if-changed={}", content.display());
    let mut packages: Vec<PathBuf> = std::fs::read_dir(content)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("package.toml").is_file())
        .collect();
    packages.sort();
    let mut out = String::from("pub const BAKED: &[(&str, &[(&str, &[u8])])] = &[\n");
    for dir in &packages {
        let name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .expect("a package folder's name is text");
        let mut list = Vec::new();
        files(dir, dir, &mut list);
        // A checkout without its Git LFS content holds pointer text where
        // the art goes. The package is left out of the build, as the game
        // leaves it out at run time (`workspace::is_lfs_pointer`), with a
        // warning naming it and the fix; a later `git lfs pull` rebuilds
        // with it (its files are watched).
        let pointer = list.iter().map(|(_, path)| path).find(|path| {
            let head = std::fs::read(path).unwrap_or_default();
            head.len() < 1024 && head.starts_with(b"version https://git-lfs.github.com/spec/v1\n")
        });
        if let Some(path) = pointer {
            println!(
                "cargo:warning=content package {name:?} left out: {} is a Git LFS pointer, not \
                 the file. Run `git lfs pull` in the checkout (a lab host does it after each checkout)",
                path.display()
            );
            for (_, path) in &list {
                if let Ok(abs) = std::fs::canonicalize(path) {
                    println!("cargo:rerun-if-changed={}", abs.display());
                }
            }
            continue;
        }
        out.push_str(&format!("    ({name:?}, &[\n"));
        for (rel, path) in list {
            let abs =
                std::fs::canonicalize(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            println!("cargo:rerun-if-changed={}", abs.display());
            out.push_str(&format!(
                "        ({rel:?}, include_bytes!({:?}).as_slice()),\n",
                abs.display().to_string()
            ));
        }
        out.push_str("    ]),\n");
    }
    out.push_str("];\npub const LOOSE: Option<&str> = None;\n");
    std::fs::write(out_dir.join("packages_baked.rs"), out).expect("packages_baked.rs");
}
