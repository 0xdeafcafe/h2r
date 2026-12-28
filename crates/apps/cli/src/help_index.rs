//! `h2 --help`, `h2 help [--all|COMMAND]` and the help of the commands
//! `main.rs` parses itself (docs/apps/cli/help.md).

use anyhow::{Result, bail};
use cli_help::{Group, Index};
#[cfg(any(feature = "desktop", test))]
use cli_help::Help;

#[cfg(any(feature = "desktop", test))]
const DISC_HELP_SEE: &[&str] = &["docs/runtime/boot.md"];

/// The commands of the full build, grouped by task. The first groups hold
/// what people use first; the hidden ones show with `h2 help --all`.
#[cfg(feature = "desktop")]
pub(crate) static INDEX: Index = Index {
    name: "h2",
    about: "h2 plays, builds and edits Halo 2 from your own disc.",
    usage: &["h2 <COMMAND> [OPTIONS]", "h2 help <COMMAND>", "h2 help --all"],
    groups: &[
        Group {
            title: "Play",
            hidden: false,
            rows: &[
                ("play [DISC]", "play in a window; builds the game first if needed"),
                ("vr", "play with the VR headset"),
                ("import", "pick and import discs and Custom Edition maps"),
                ("settings list|get|set", "read or change player settings (field of view, frame rate)"),
                ("theater play FILM", "watch a recorded film in its own window"),
                ("serve DISC", "run the game headless with the agent API"),
            ],
        },
        Group {
            title: "Studio and agents",
            hidden: false,
            rows: &[
                ("agent CALL", "call a running game's agent API"),
                ("play-check", "check installed levels through a private headless game"),
                ("studio [CALL]", "open Studio and prepare the game, or send a call to a running editor"),
                ("rules", "write, check and run game type scripts"),
                ("variants", "import variants as game type presets; export a preset"),
                ("forge build|check|looks", "build, check or list Forge maps"),
                ("package prepare|check|build", "convert, check and apply content packages"),
                ("testmap MAP SCRIPT", "write a test map from a JSON edit script"),
            ],
        },
        Group {
            title: "Content",
            hidden: false,
            rows: &[
                ("maps", "list the maps on the disc; `maps install` writes content offers"),
                ("tags MAP", "list a map's tags; `tags extract|build` is the tag repository"),
                ("cache export|check MAP", "export a map for retail Xbox, this engine or MCC"),
                ("tag MAP NAME", "decode one tag"),
                ("ui MAP SCREEN", "print a UI screen's widget tree"),
                ("bitmap MAP TAG", "decode a bitmap tag to PNG"),
                ("sound MAP TAG", "export a sound tag to WAV"),
                ("font FONT TEXT", "render text with a disc font to PNG"),
                ("anim MAP TAG", "summarise an animation graph"),
                ("lighting MAP", "lighting summary, lightmap pages and bakes"),
                ("movies DISC", "convert the Bink movies to MP4"),
                ("extract [DISC] [OUT]", "copy every file off the disc"),
                ("info [DISC]", "the disc's title, sections and libraries"),
                ("ls [DISC]", "the files on the disc"),
            ],
        },
        Group {
            title: "Build",
            hidden: false,
            rows: &[
                ("build [DISC]", "lift, emit and compile the whole game image"),
                ("run [DISC]", "build if needed, then boot it natively"),
                ("update", "rebuild the game and Studio; only what changed"),
            ],
        },
        Group {
            title: "Live",
            hidden: false,
            rows: &[
                ("live", "run and administer the Xbox Live service"),
                ("coop test", "co-op over Live on this Mac: server, two accounts, two windows"),
                ("bots nav|test|verdict", "bot nav meshes and unattended bot matches"),
                ("host run|pack", "run dedicated matches for Live leases"),
                ("server-map strip|verify", "make and check a dedicated server's map"),
            ],
        },
        Group {
            title: "Lab",
            hidden: false,
            rows: &[("lab", "run levels, replays and benchmarks on another Mac")],
        },
        Group {
            title: "More content tools",
            hidden: true,
            rows: &[
                ("collision MAP TAG", "summarise a coll/phmo tag; --obj exports geometry"),
                ("object MAP TAG", "an object tag, its model and default variant"),
                ("strings MAP", "a map's localized text"),
                ("effect MAP TAG", "print an effect-family tag"),
                ("lights MAP", "the light tags a map defines"),
                ("shader MAP TAG", "print the material a shader tag resolves to"),
                ("hs MAP", "verify and print HaloScript"),
                ("extract-shaders --out DIR", "write every distinct vertex and pixel shader"),
                ("extract-xbe [DISC] [OUT]", "copy default.xbe off the disc"),
                ("import-mappack ISO", "install the Map Pack disc's maps"),
                ("pogo kit|models", "add the pogo stick to a map, or export its looks"),
                ("flood-pod kit|model", "add Firefight's Flood pod to a map, or export it"),
                ("firefight kit MAP", "build a Firefight package from a disc map"),
                ("superbounce scan MAP", "bounce strips and forced-crouch spots in a map"),
                ("siege layout MAP", "scaffold a Siege layout"),
                ("hud preview|sheet", "draw HUD kits over the retail HUD"),
                ("sandbox explain", "the role ladder's facet fills for a sandbox"),
                ("games list|explain", "the games this build hosts and their capability answers"),
                ("map testbuild", "builder load-test maps"),
                ("h1 info|tags|bitmap", "read Halo 1 maps"),
                ("render-census MAP|all", "the content the native renderer refuses"),
            ],
        },
        Group {
            title: "Build internals",
            hidden: true,
            rows: &[
                ("lift", "lower discovered functions to IR"),
                ("emit", "generate C and compile the host's objects"),
                ("analyze", "function discovery, coverage and prune reports"),
                ("fpstats", "floating-point and SIMD instruction mix"),
                ("symbols", "identify statically linked XDK functions"),
                ("disasm ADDR [COUNT]", "decode instructions at an address"),
                ("graph", "the image's call and global-data graph"),
                ("port plumb", "rewrite a draft port's plumbing"),
                ("zword export|build", "index the image and apply names in Zword"),
            ],
        },
        Group {
            title: "Debug",
            hidden: true,
            rows: &[
                ("sim run|batch|compare", "bot matches without rendering, faster than real time"),
                ("film stat FILE", "report a film's keyframes and field change rates"),
                ("mem postmortem", "explain a recorded process memory increase"),
                ("lockstep A B", "compare two lockstep traces"),
                ("coop-probe diff A B", "compare two co-op hash logs"),
                ("parity", "compare a running level with its Halo 1 source"),
                ("profile SCENARIO", "sample a benchmark scenario (needs --features perf)"),
                ("bench run|list|compare", "repeatable benchmarks as JSON (needs --features perf)"),
                ("complete -- WORD...", "print shell completion candidates"),
            ],
        },
    ],
    examples: &["h2 play", "h2 play --level lockout", "h2 agent status", "h2 help import"],
    see: &["docs/apps/cli/help.md"],
    more: "Run `h2 help <COMMAND>` for a command's options, `h2 help --all` for every command.",
};

/// The commands of the headless host build.
#[cfg(not(feature = "desktop"))]
pub(crate) static INDEX: Index = Index {
    name: "h2",
    about: "h2 runs a Halo 2 host: a headless game, bot matches and dedicated Live matches.",
    usage: &["h2 <COMMAND> [OPTIONS]", "h2 help <COMMAND>"],
    groups: &[
        Group {
            title: "Host",
            hidden: false,
            rows: &[
                ("serve DISC", "run headless with the agent API; --system-link --host-light"),
                ("host run|pack", "run dedicated matches for Live leases"),
                ("agent CALL", "call a running game's agent API"),
                ("play-check", "check installed levels through a private headless game"),
                ("sim run|batch|compare", "bot matches without rendering"),
                ("theater play FILM", "replay a host film headlessly"),
                ("film stat FILE", "report a film's keyframes and field change rates"),
                ("mem postmortem", "explain a recorded process memory increase"),
            ],
        },
        Group {
            title: "Offline tools",
            hidden: false,
            rows: &[(
                "rules, variants, ...",
                "run in h2-tools beside h2: `h2-tools --help` lists them",
            )],
        },
    ],
    examples: &["h2 serve disc/halo2.iso --system-link --host-light", "h2 agent status"],
    see: &["docs/apps/cli/help.md"],
    more: "Run `h2 help <COMMAND>` for a command's options.",
};

/// `h2 help [--all | COMMAND...]`: the list, or the command's own help
/// (`h2 help sim run` is `h2 sim run --help`). Returns the words to run
/// instead when a command's help is wanted.
pub(crate) fn help_command(words: Vec<String>) -> Result<Vec<String>> {
    match words.first().map(String::as_str) {
        None => {
            print!("{}", INDEX.render(false));
            std::process::exit(0)
        }
        Some("--all" | "-a") => {
            print!("{}", INDEX.render(true));
            std::process::exit(0)
        }
        Some(_) => {
            let mut run = words;
            run.push("--help".into());
            Ok(run)
        }
    }
}

/// The error for a command word `h2` does not know.
pub(crate) fn unknown_command(word: &str) -> anyhow::Error {
    let known = INDEX.commands();
    let mut msg = format!("unknown command `{word}`");
    if let Some(near) = cli_help::closest(word, &known) {
        msg.push_str(&format!("\n  did you mean `{near}`?"));
    }
    anyhow::anyhow!("{msg}\n\nRun `h2 help` for the commands, `h2 help --all` for every one.")
}

/// Prints `h2 --help`.
pub(crate) fn print_index() -> ! {
    print!("{}", INDEX.render(false));
    std::process::exit(0)
}

/// Errors for `h2` with no command.
pub(crate) fn no_command() -> Result<()> {
    bail!("{}", INDEX.render(false))
}

#[cfg(any(feature = "desktop", test))]
pub(crate) static INFO: Help = Help {
    name: "h2 info",
    usage: &["h2 info [DISC]"],
    summary: "Print the disc's title, build, sections, kernel imports and libraries.",
    commands: &[],
    options: &[],
    sections: &[DISC_ARG],
    examples: &["h2 info", "h2 info disc/halo2.iso"],
    see: DISC_HELP_SEE,
};

#[cfg(any(feature = "desktop", test))]
pub(crate) static LS: Help = Help {
    name: "h2 ls",
    usage: &["h2 ls [DISC]"],
    summary: "List the files on the disc with their sizes.",
    commands: &[],
    options: &[],
    sections: &[DISC_ARG],
    examples: &["h2 ls", "h2 ls disc/halo2.iso"],
    see: DISC_HELP_SEE,
};

#[cfg(any(feature = "desktop", test))]
pub(crate) static EXTRACT: Help = Help {
    name: "h2 extract",
    usage: &["h2 extract [DISC] [OUT_DIR] [--force]", "h2 extract-xbe [DISC] [OUT_FILE] [--force]"],
    summary: "Copy every file (or just default.xbe) off the disc.",
    commands: &[
        ("extract", "copy every file to OUT_DIR (default: disc/extracted)"),
        ("extract-xbe", "copy default.xbe to OUT_FILE (default: disc/default.xbe)"),
    ],
    options: &[("--force", "replace existing output (never the disc being read)")],
    sections: &[DISC_ARG],
    examples: &["h2 extract", "h2 extract disc/halo2.iso /tmp/halo2 --force", "h2 extract-xbe disc/halo2.iso /tmp/default.xbe"],
    see: DISC_HELP_SEE,
};

#[cfg(any(feature = "desktop", test))]
pub(crate) static DISASM: Help = Help {
    name: "h2 disasm",
    usage: &["h2 disasm [DISC] ADDR [COUNT]"],
    summary: "Decode instructions at a virtual address.",
    commands: &[],
    options: &[],
    sections: &[DISC_ARG],
    examples: &["h2 disasm 0x1a2b3c", "h2 disasm 0x1a2b3c 40"],
    see: DISC_HELP_SEE,
};

#[cfg(any(feature = "desktop", test))]
pub(crate) static ANALYZE: Help = Help {
    name: "h2 analyze",
    usage: &[
        "h2 analyze [DISC] [--names FILE] [--functions FILE] [--against FILE] [--explain ADDR]...",
        "h2 analyze [DISC] --prune-report [--replaced FILE] [--libraries [--declared FILE]] [--why ADDR]...",
    ],
    summary: "Discover functions and report coverage, or what leaving replaced entries out of the lift would drop.",
    commands: &[],
    options: &[
        ("--functions <FILE>", "write the discovered functions to FILE"),
        ("--against <FILE>", "compare with a Zword functions TSV"),
        ("--names <FILE>", "supply image-bound starts and labels (as for h2 zword build)"),
        ("--explain <ADDR>", "show how each byte near ADDR was claimed (repeatable)"),
        ("--force", "replace an existing --functions file"),
        ("--prune-report", "print a TSV of what dropping the replaced entries would drop; drops nothing"),
        ("--replaced <FILE>", "the replaced entries list"),
        ("--libraries", "also drop library sections whose kept entries are all replaced or declared"),
        ("--declared <FILE>", "with --libraries: the declared entries list"),
        ("--why <ADDR>", "print only the chain from ADDR to what keeps it, or what drops it"),
    ],
    sections: &[DISC_ARG],
    examples: &["h2 analyze", "h2 analyze --functions /tmp/functions.txt", "h2 analyze --prune-report --replaced entries.txt"],
    see: &["docs/recompiler/emit/lift-pruning.md"],
};

#[cfg(any(feature = "desktop", test))]
pub(crate) static FPSTATS: Help = Help {
    name: "h2 fpstats",
    usage: &["h2 fpstats [DISC] [--root ADDR]..."],
    summary: "Count the floating-point and SIMD instruction mix, control-word writes and compare idioms.",
    commands: &[],
    options: &[("--root <ADDR>", "add a starting point for the reachability split (repeatable)")],
    sections: &[DISC_ARG],
    examples: &["h2 fpstats", "h2 fpstats --root 0x1a2b3c"],
    see: DISC_HELP_SEE,
};

#[cfg(any(feature = "desktop", test))]
pub(crate) static SYMBOLS: Help = Help {
    name: "h2 symbols",
    usage: &["h2 symbols [DISC] [--list] [--no-xcheck] [--db DIR]"],
    summary: "Identify statically linked XDK library functions (needs scripts/setup-xbsymboldb.sh).",
    commands: &[],
    options: &[
        ("--list", "print every identified function"),
        ("--no-xcheck", "skip the cross-check against the image"),
        ("--db <DIR>", "the symbol database (default: the one the setup script makes)"),
    ],
    sections: &[DISC_ARG],
    examples: &["h2 symbols", "h2 symbols --list"],
    see: DISC_HELP_SEE,
};

#[cfg(any(feature = "desktop", test))]
pub(crate) static LIFT: Help = Help {
    name: "h2 lift",
    usage: &["h2 lift [DISC] [--stats] [--histogram] [--dump ADDR]... [--run-entry]"],
    summary: "Lower the discovered functions to IR: coverage, mnemonic counts, one function's IR, or run from the entry.",
    commands: &[],
    options: &[
        ("--stats", "coverage (the default)"),
        ("--histogram", "mnemonic counts"),
        ("--dump <ADDR>", "print one function's IR (repeatable)"),
        ("--run-entry", "interpret from the entry to the first kernel call"),
    ],
    sections: &[DISC_ARG],
    examples: &["h2 lift", "h2 lift --histogram", "h2 lift --dump 0x1a2b3c"],
    see: &["docs/runtime/boot.md"],
};

#[cfg(any(feature = "desktop", test))]
pub(crate) static EMIT: Help = Help {
    name: "h2 emit",
    usage: &["h2 emit [DISC] [--out DIR] [--arch TARGET] [--jobs N] [--no-build] [--run-entry]"],
    summary: "Generate C from the lifted image and compile the host's objects.",
    commands: &[],
    options: &[
        ("--out <DIR>", "where to write (default: $TMPDIR/h2gen)"),
        ("--arch <TARGET>", "host, all, arm64, x86_64, tvos, ios, android, windows or x86_64-linux (default: host)"),
        ("--jobs <N>", "compile this many objects at once"),
        ("--no-build", "generate the C and stop"),
        ("--run-entry", "run the entry through the generated code"),
        ("--abi-header <FILE>", "write the ABI header to FILE"),
        ("--no-emit-cache", "ignore the emit receipt and lift again"),
        ("--allow-repo-output", "allow --out inside the repository"),
        ("--passes <SPEC>", "IR passes: default|all|none|NAME|-NAME, comma separated (default: $H2_PASSES, else default)"),
    ],
    sections: &[
        DISC_ARG,
        (
            "ENVIRONMENT",
            &[
                ("H2_OBJ_CACHE", "shared object cache (default: <out>/obj)"),
                ("H2_OBJ_CACHE_MAX", "cache cap (default 4G; off keeps all)"),
                ("H2_OPT", "clang optimisation level"),
                ("H2_DEBUG", "debug info in the objects"),
            ],
        ),
    ],
    examples: &["h2 emit --out /tmp/h2gen", "h2 emit --arch all --jobs 8", "h2 emit --no-build"],
    see: &["docs/recompiler/emit/build-cache.md"],
};

#[cfg(any(feature = "desktop", test))]
const DISC_ARG: (&str, &[(&str, &str)]) = (
    "DISC",
    &[("DISC", "an .iso or default.xbe (default: $H2_DISC, then the first .iso in disc/)")],
);

/// The help of a command `main.rs` parses itself.
#[cfg(any(feature = "desktop", test))]
pub(crate) fn disc_help(cmd: &str) -> Option<&'static Help> {
    Some(match cmd {
        "info" => &INFO,
        "ls" => &LS,
        "extract" | "extract-xbe" => &EXTRACT,
        "disasm" => &DISASM,
        "analyze" => &ANALYZE,
        "fpstats" => &FPSTATS,
        "symbols" => &SYMBOLS,
        "lift" => &LIFT,
        "emit" => &EMIT,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_fits_and_lists_every_group() {
        let text = INDEX.render(false);
        assert!(text.lines().all(|l| l.chars().count() <= cli_help::WIDTH), "{text}");
        assert!(text.contains("\nPLAY\n"));
        assert!(!text.contains("\nDEBUG\n"), "hidden groups stay hidden");
        assert!(INDEX.render(true).contains("\nDEBUG\n"));
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn index_snapshot() {
        cli_help::assert_snapshot(env!("CARGO_MANIFEST_DIR"), "tests/help/h2.txt", &INDEX.render(false));
        cli_help::assert_snapshot(env!("CARGO_MANIFEST_DIR"), "tests/help/h2-all.txt", &INDEX.render(true));
    }

    /// Every command word `main` dispatches is listed.
    #[cfg(feature = "desktop")]
    #[test]
    fn every_dispatched_command_is_listed() {
        let listed = INDEX.commands();
        for word in [
            "build", "run", "update", "play", "vr", "serve", "agent", "studio", "lab", "settings", "sim", "theater", "film",
            "mem", "host", "live", "coop", "coop-probe", "bots", "server-map", "lockstep", "parity", "play-check", "import",
            "import-mappack", "maps", "tags", "tag", "ui", "bitmap", "sound", "font", "anim", "lighting", "movies",
            "extract", "extract-xbe", "info", "ls", "lift", "emit", "analyze", "fpstats", "symbols", "disasm",
            "graph", "port", "zword", "pogo", "flood-pod", "firefight", "forge", "package", "testmap", "rules",
            "variants", "collision", "object", "strings", "effect", "lights", "shader", "hs", "extract-shaders",
            "superbounce", "siege", "hud", "sandbox", "games", "map", "cache", "h1", "render-census", "profile", "bench", "complete",
        ] {
            assert!(listed.contains(word), "`{word}` is not in the h2 command list");
        }
    }

    #[test]
    fn the_disc_commands_have_help() {
        for cmd in ["info", "ls", "extract", "extract-xbe", "disasm", "analyze", "fpstats", "symbols", "lift", "emit"] {
            let h = disc_help(cmd).expect(cmd);
            assert!(h.render().lines().all(|l| l.chars().count() <= cli_help::WIDTH), "{cmd}");
        }
    }

    #[test]
    fn a_mistyped_command_is_suggested() {
        let e = unknown_command("plya").to_string();
        assert!(e.contains("did you mean `play"), "{e}");
    }
}
