//! Bake the UI sample states and package the announcer clips.

use std::path::{Path, PathBuf};

#[path = "../../../content/announcer/start_lines.rs"]
mod start_lines;

fn walk(dir: &Path, exts: &[&str], files: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, exts, files);
        } else if p.extension().is_some_and(|x| exts.iter().any(|e| x == *e)) {
            files.push(p);
        }
    }
}

fn main() {
    ui_docs();
    start_clips();
}

/// Package the two type lines with the same mixer format as the medals.
fn start_clips() {
    let root = Path::new("../../../content/announcer");
    println!("cargo:rerun-if-changed={}", root.display());
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    for id in ["firefight", "siege"] {
        let name = format!("{id}.wav");
        let path = root.join(&name);
        let authored = match std::fs::read(&path) {
            Ok(bytes) if !bytes.starts_with(b"version https://git-lfs") => Some(bytes),
            Ok(_) => None,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => panic!("{}: {e}", path.display()),
        };
        let bytes = authored.unwrap_or_else(|| start_lines::wav(id).expect("known start line"));
        std::fs::write(out.join(name), bytes).expect("write start clip");
    }
}

/// Bake the retail screens' sample states for previews. Our screens,
/// `design.yaml` and the settings pages are not baked: they come from the
/// `ui` package (`src/ui_kit/data/docs.rs`).
fn ui_docs() {
    let abs = |p: &Path| {
        std::fs::canonicalize(p)
            .unwrap_or_else(|e| panic!("{}: {e}", p.display()))
            .display()
            .to_string()
    };
    let mut out = String::new();
    let samples = Path::new("../../../content/ui/retail-samples");
    println!("cargo:rerun-if-changed={}", samples.display());
    out.push_str("pub const RETAIL_SAMPLES: &[(&str, &str)] = &[\n");
    let mut paths = Vec::new();
    walk(samples, &["yaml"], &mut paths);
    paths.sort();
    for path in paths {
        let name = path.file_stem().and_then(|s| s.to_str()).expect("sample name");
        let p = abs(&path);
        println!("cargo:rerun-if-changed={p}");
        out.push_str(&format!("    ({name:?}, include_str!({p:?})),\n"));
    }
    out.push_str("];\n");
    let dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    std::fs::write(dir.join("ui_baked.rs"), out).expect("ui_baked.rs");
}
