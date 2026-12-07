// The help of `h2 sound`.
use cli_help::Help;

pub(crate) static HELP: Help = Help {
    name: "h2 sound",
    usage: &[
        "h2 sound MAP TAG [--out <DIR>] [--force] [--disc <ISO>]",
        "h2 sound --all MAP [--out <DIR>] [--force] [--check-durations] [--disc <ISO>]",
    ],
    summary: "Write a snd! tag as 16-bit WAV files, or check that every sound decodes.",
    commands: &[],
    options: &[
        ("--out <DIR>", "where to write <tag>.r<range>p<perm>.wav (default: ./h2-sounds)"),
        ("--force", "replace existing files"),
        ("--all", "check every snd! tag; writes only with --out; exit 1 if any fails"),
        ("--check-durations", "with --all: also check max play time and block sizes"),
        ("--disc <ISO>", "the disc to read (default: $H2_DISC, else disc/*.iso)"),
    ],
    sections: &[],
    examples: &[
        "h2 sound lockout 'sound\\weapons\\battle_rifle\\fire' --out /tmp/snd",
        "h2 sound --all lockout",
        "h2 sound --all lockout --check-durations",
    ],
    see: &[],
};
