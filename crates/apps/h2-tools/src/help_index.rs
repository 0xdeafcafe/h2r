//! `h2-tools --help` and `h2-tools help [--all|COMMAND]` (docs/apps/cli/help.md).

use anyhow::Result;
use cli_help::{Group, Index};

/// The offline tools, grouped by task; `h2 <tool>` runs the same words.
pub(crate) static INDEX: Index = Index {
    name: "h2-tools",
    about: "The offline map, tag and script tools; `h2 <tool>` runs the same words.",
    usage: &["h2-tools <COMMAND> [OPTIONS]", "h2-tools help <COMMAND>", "h2-tools help --all"],
    groups: &[
        Group {
            title: "Scripts and game types",
            hidden: false,
            rows: &[
                ("rules", "write, check, run and ship game type scripts"),
                ("variants", "import variants as game type presets; export a preset"),
                ("hs MAP", "verify and print a map's HaloScript"),
                ("forge build|check DOC", "build or verify a local Forge map"),
                ("package check|build DIR...", "check package folders, or apply them to a map"),
                ("testmap MAP SCRIPT", "write a test map from a JSON edit script"),
            ],
        },
        Group {
            title: "Maps and tags",
            hidden: false,
            rows: &[
                ("maps [DISC]", "map headers and tag counts on the disc"),
                ("tags MAP [GROUP]", "list a map's tags"),
                ("tags extract|build", "the tag repository"),
                ("tags project|edits", "the workspace's projects and edit files"),
                ("tag MAP NAME [GROUP]", "decode one tag"),
                ("cache export|check|import MAP", "export a map for retail Xbox, this engine, Vista or MCC; import a Vista map"),
                ("strings MAP", "a map's localized text"),
            ],
        },
        Group {
            title: "Inspect and validate content",
            hidden: false,
            rows: &[
                ("sound MAP TAG", "export a sound tag to WAV; --all validates every sound"),
                ("anim MAP TAG", "summarise an animation graph; --all validates them"),
                ("collision MAP TAG", "summarise a coll/phmo tag; --obj exports geometry"),
                ("object MAP TAG", "an object tag, its model and default variant"),
                ("effect MAP TAG", "print an effect-family tag as a tree"),
                ("lights MAP", "the light tags a map defines, and where each comes from"),
                ("shader MAP TAG", "print the material a shader tag resolves to"),
            ],
        },
        Group {
            title: "More",
            hidden: true,
            rows: &[
                ("firefight kit MAP", "build a Firefight package from a disc map"),
                ("hud preview|sheet", "draw HUD kits over the retail HUD"),
                ("siege layout MAP", "scaffold a Siege layout from a map's flags and starts"),
                ("superbounce scan MAP", "bounce strips and forced-crouch spots in a map"),
                ("playspace MAP...", "play-space histograms of maps' collision"),
                ("building report|make", "cut levels into building pieces; fill a plan"),
                ("structures find|show", "whole structures in levels, with picture sheets"),
                ("recipe share MAP", "share a map you made as what others build it from"),
                ("palettes list", "everything the maps place, sorted into palettes"),
                ("sandbox explain", "the role ladder's facet fills for a sandbox or mix"),
                ("games list|explain", "the games this build hosts and their capability answers"),
                ("map testbuild", "builder load-test maps for H2_MAP_DIR"),
                ("extract-shaders --out DIR", "write every distinct vertex and pixel shader"),
            ],
        },
    ],
    examples: &["h2-tools rules check my.rules", "h2-tools maps", "h2-tools sound lockout --all", "h2-tools help rules"],
    see: &["docs/apps/h2-tools/cli-tools.md"],
    more: "<MAP> is a disc map name (ascension) or a .map file. Without --disc the tools read $H2_DISC, then the .iso in disc/.\nRun `h2-tools help <COMMAND>` for a command's options, `h2-tools help --all` for every one.",
};

/// `help [--all | COMMAND...]`: prints the list, or returns the words that
/// run the command's own `--help`.
pub(crate) fn help_command(words: Vec<String>) -> Result<Vec<String>> {
    match words.first().map(String::as_str) {
        None => print_index(false),
        Some("--all" | "-a") => print_index(true),
        Some(_) => {
            let mut run = words;
            run.push("--help".into());
            Ok(run)
        }
    }
}

pub(crate) fn print_index(all: bool) -> ! {
    print!("{}", INDEX.render(all));
    std::process::exit(0)
}

/// The error for a command word h2-tools does not know.
pub(crate) fn unknown_command(word: &str) -> anyhow::Error {
    let mut msg = format!("h2-tools has no command `{word}`");
    if let Some(near) = cli_help::closest(word, &INDEX.commands()) {
        msg.push_str(&format!("\n  did you mean `{near}`?"));
    }
    anyhow::anyhow!("{msg}\n\nRun `h2-tools help` for the commands, `h2-tools help --all` for every one.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_fits_and_lists_every_tool() {
        let text = INDEX.render(false);
        assert!(text.lines().all(|l| l.chars().count() <= cli_help::WIDTH), "{text}");
        let listed = INDEX.commands();
        for tool in [
            "rules", "variants", "firefight", "forge", "package", "sandbox", "games", "map", "cache", "testmap", "maps", "tags", "tag",
            "sound", "anim", "collision", "superbounce", "playspace", "building", "structures", "recipe", "palettes", "siege", "hud", "object", "strings", "effect",
            "lights", "shader", "hs", "extract-shaders",
        ] {
            assert!(listed.contains(tool), "`{tool}` is not in the h2-tools list");
        }
    }

    #[test]
    fn index_snapshot() {
        cli_help::assert_snapshot(env!("CARGO_MANIFEST_DIR"), "tests/help/h2-tools.txt", &INDEX.render(false));
        cli_help::assert_snapshot(env!("CARGO_MANIFEST_DIR"), "tests/help/h2-tools-all.txt", &INDEX.render(true));
    }
}
