//! The campaign-cards cache stores a built map and its bitmap IDs together.
//! A change to the card compiler or its encoders invalidates both.

use std::path::{Path, PathBuf};

fn sources(dir: &Path, files: &mut Vec<PathBuf>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.expect("source directory entry").path();
        if path.is_dir() {
            sources(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
}

fn main() {
    let mut files = vec![
        PathBuf::from("../../../Cargo.lock"),
        PathBuf::from("../../formats/content/src/map_list.rs"),
    ];
    for dir in [
        "../../formats/campaign-cards/src",
        "../../formats/map/src",
        "../../formats/tags/src",
    ] {
        sources(Path::new(dir), &mut files);
    }
    files.sort();
    // FNV-1a over relative file names and contents, independent of checkout.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for file in files {
        println!("cargo:rerun-if-changed={}", file.display());
        let bytes = std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        for &byte in file.to_string_lossy().as_bytes().iter().chain(&bytes) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    println!("cargo:rustc-env=CAMPAIGN_CARDS_SOURCE_HASH={hash:016x}");
}
