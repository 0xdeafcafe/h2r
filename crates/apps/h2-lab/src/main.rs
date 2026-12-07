//! The `h2-lab` binary. `h2 lab ...` runs it with the same words
//! (docs/apps/cli/lab.md). The lab is not part of the `h2` a player installs.

fn main() {
    // The tag definitions, before any command reads one.
    tags::defs::install(tag_defs_data::FILES);
    #[cfg(unix)]
    if let Err(error) = h2_lab::run(std::env::args().skip(1).collect()) {
        eprintln!("Error: {error:#}");
        std::process::exit(1);
    }
    #[cfg(not(unix))]
    {
        eprintln!("h2-lab needs Unix sockets");
        std::process::exit(1);
    }
}
