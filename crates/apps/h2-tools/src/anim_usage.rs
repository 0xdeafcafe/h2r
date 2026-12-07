// The help of `h2 anim`.
use cli_help::Help;

pub(crate) static HELP: Help = Help {
    name: "h2 anim",
    usage: &[
        "h2 anim MAP TAG [--anim <NAME>] [--json <PATH>] [--force] [--actions] [--disc <ISO>]",
        "h2 anim --all [MAP] [--disc <ISO>]",
    ],
    summary: "Print a jmad animation graph, or check that every animation decodes.",
    commands: &[],
    options: &[
        ("--anim <NAME>", "show one animation in detail"),
        ("--json <PATH>", "write every sampled frame of --anim (or of all) to PATH"),
        ("--force", "replace an existing --json file"),
        ("--actions", "list every action"),
        ("--all", "decode every frame of every animation; exit 1 if any fails"),
        ("--disc <ISO>", "the disc to read (default: $H2_DISC, else disc/*.iso)"),
    ],
    sections: &[],
    examples: &[
        "h2 anim lockout 'objects\\characters\\masterchief\\masterchief'",
        "h2 anim lockout 'objects\\characters\\masterchief\\masterchief' --json /tmp/mc.json",
        "h2 anim --all lockout",
    ],
    see: &[],
};
