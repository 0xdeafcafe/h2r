//! Writes `$OUT_DIR/ui_files.rs`: the files of the `ui` package that the
//! game's screens are described and drawn with (`design.yaml`, `icons.yaml`,
//! `links.yaml`, `parts.yaml`, `screens/`, `settings/` and the pictures
//! of `art/`), each by its path in the package and `include_bytes!`d, since
//! a page has no checkout to read them from
//! (docs/apps/studio-web/web-editor.md, "UI screens"). Without the `screens`
//! feature, or for a target the crate is empty on, there are none.

use std::path::{Path, PathBuf};

const PACKAGE: &str = "../../../content/ui";

fn files(dir: &Path, ending: &str, out: &mut Vec<PathBuf>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for path in entries.flatten().map(|e| e.path()) {
        if path.is_dir() {
            files(&path, ending, out);
        } else if path.extension().is_some_and(|e| e == ending) {
            out.push(path);
        }
    }
}

fn main() {
    let package = Path::new(PACKAGE);
    let wanted = std::env::var_os("CARGO_FEATURE_SCREENS").is_some()
        && std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch == "wasm32");
    let mut all = Vec::new();
    if wanted {
        for file in ["design.yaml", "icons.yaml", "links.yaml", "parts.yaml"] {
            println!("cargo:rerun-if-changed={PACKAGE}/{file}");
            all.push(package.join(file));
        }
        for (dir, ending) in [("screens", "yaml"), ("settings", "yaml"), ("art", "png")] {
            files(&package.join(dir), ending, &mut all);
        }
        all.sort();
    }
    let mut out = String::from("pub const UI: &[(&str, &[u8])] = &[\n");
    for path in &all {
        let name = path.strip_prefix(package).expect("a file of the package").to_string_lossy().replace('\\', "/");
        let full = std::fs::canonicalize(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        println!("cargo:rerun-if-changed={}", full.display());
        out.push_str(&format!("    ({name:?}, include_bytes!({:?}).as_slice()),\n", full.display().to_string()));
    }
    out.push_str("];\n");
    let dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(dir.join("ui_files.rs"), out).expect("ui_files.rs");
}
