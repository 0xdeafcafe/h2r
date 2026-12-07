use super::*;

static DEMO: Help = Help {
    name: "h2 demo",
    usage: &["h2 demo <MAP> [--out <DIR>] [--force]"],
    summary: "Does the demo thing to a map.",
    commands: &[],
    options: &[
        ("--out <DIR>", "where to write (default: the current folder)"),
        ("-f, --force", "replace existing files"),
        ("--a-very-long-flag-name <VALUE_OF_SOME_KIND>", "its description sits under it"),
    ],
    sections: &[],
    examples: &["h2 demo ascension --out /tmp/demo"],
    see: &["docs/apps/cli/help.md"],
};

#[test]
fn render_is_uniform_and_fits_the_width() {
    let text = DEMO.render();
    assert!(text.starts_with("USAGE\n  h2 demo"));
    for section in ["\nOPTIONS\n", "\nEXAMPLES\n", "\nSEE\n"] {
        assert!(text.contains(section), "{section:?} missing");
    }
    assert!(text.lines().all(|l| l.chars().count() <= WIDTH), "{text}");
    assert!(text.contains("  -h, --help"));
}

#[test]
fn flags_are_read_from_the_option_names() {
    let flags = DEMO.flags();
    for f in ["--out", "-f", "--force", "--help", "-h", "--a-very-long-flag-name"] {
        assert!(flags.contains(f), "{f}");
    }
}

#[test]
fn unknown_flag_suggests_the_closest() {
    let e = DEMO.unknown("--frce").to_string();
    assert!(e.contains("did you mean `--force`?"), "{e}");
    assert!(e.contains("h2 demo --help"), "{e}");
    assert!(!DEMO.unknown("--zzzzzz").to_string().contains("did you mean"));
}

#[test]
fn long_text_wraps() {
    let t = wrap(&"word ".repeat(40), 10, 10);
    assert!(t.lines().count() > 1);
    assert!(t.lines().skip(1).all(|l| l.chars().count() <= WIDTH));
}
