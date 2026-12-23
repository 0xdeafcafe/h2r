//! `cargo xtask tags-gen` runs this: print `tags::rustgen::generate` for the
//! simulation's groups (docs/engine/sim-tags/tag-store.md).
//!
//! `tags_gen <out>` writes the file; `tags_gen --check <file>` exits 1 when
//! `file` differs from what would be written.

fn main() {
    tags::defs::install(tag_defs_data::FILES);
    let text = tags::rustgen::generate(
        tags::defs::Defs::builtin(),
        tags::rustgen::SIM_GROUPS,
        tags::rustgen::LAZY_GROUPS,
        tags::rustgen::SIM_LAYERS,
        tags::rustgen::GUEST_VIEWS,
    );
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["--check", file] => {
            if std::fs::read_to_string(file).ok().as_deref() != Some(text.as_str()) {
                eprintln!("{file} is stale: run `cargo xtask tags-gen`");
                std::process::exit(1);
            }
        }
        [out] => std::fs::write(out, text).unwrap_or_else(|e| panic!("writing {out}: {e}")),
        _ => {
            eprintln!("usage: tags_gen <out> | tags_gen --check <file>");
            std::process::exit(2);
        }
    }
}
