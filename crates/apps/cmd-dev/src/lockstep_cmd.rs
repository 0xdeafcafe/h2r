//! `h2 lockstep A B`: compare two determinism traces (`H2_LOCKSTEP`,
//! crates/extensions/lockstep, docs/extensions/game/high-framerate.md).

use anyhow::{Context, Result};
use cli_help::Help;

static HELP: Help = Help {
    name: "h2 lockstep",
    usage: &["h2 lockstep <TRACE_A> <TRACE_B>"],
    summary: "Compare two determinism traces and print the first record that differs.",
    commands: &[],
    options: &[],
    sections: &[
        ("ARGUMENTS", &[
            ("TRACE_A, TRACE_B", "traces written by runs with H2_LOCKSTEP=FILE"),
        ]),
        ("OUTPUT", &[
            ("first difference", "logical clock, game tick and the RAM megabytes that changed"),
        ]),
        ("EXIT STATUS", &[
            ("0", "the traces are identical"),
            ("1", "the traces differ"),
        ]),
    ],
    examples: &["h2 lockstep /tmp/a.trace /tmp/b.trace", "h2 lockstep a.trace b.trace && echo identical"],
    see: &["docs/extensions/game/high-framerate.md"],
};

/// The process exit code.
pub fn run(args: Vec<String>) -> Result<i32> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        HELP.exit();
    }
    if let Some(flag) = args.iter().find(|a| a.starts_with('-')) {
        return Err(HELP.unknown(flag));
    }
    let [a, b] = args.as_slice() else {
        return Err(HELP.error("expected two trace files"));
    };
    let read = |p: &str| -> Result<lockstep::Trace> {
        let text = std::fs::read_to_string(p).with_context(|| format!("reading {p}"))?;
        lockstep::Trace::parse(&text).map_err(|e| anyhow::anyhow!("{p}: {e}"))
    };
    let (ta, tb) = (read(a)?, read(b)?);
    let verdict = lockstep::compare(&ta, &tb);
    println!("{a}: {} ticks, {} records", ta.ticks(), ta.records.len());
    println!("{b}: {} ticks, {} records", tb.ticks(), tb.records.len());
    println!("{verdict}");
    Ok(if verdict.identical() { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}
