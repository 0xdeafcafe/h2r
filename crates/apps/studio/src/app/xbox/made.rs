//! A level that was made for the original Xbox: what came of it, how far one
//! is, and the words that go beside its file. The browser's Studio
//! (`app/browser/xbox.rs`) has these too.
use std::fmt::Write as _;

use ::content::disc_mark;
use ::workspace::xbox::Check;

/// A level made for the original Xbox.
pub(crate) struct Made {
    pub check: Check,
    /// The file, kept for the export; none when something stops it. The
    /// browser's page keeps it out of Studio's memory.
    #[cfg(feature = "native")]
    pub bytes: Option<Vec<u8>>,
    /// It holds something built from the player's own disc.
    pub of_disc: bool,
}

/// How far the export is.
pub(crate) enum State<'a> {
    /// Nothing is begun: what it takes is said first.
    #[cfg(not(feature = "native"))]
    Offered(String),
    /// The step it is at, and how much is behind it.
    #[cfg(not(feature = "native"))]
    Step(&'a str, f32),
    #[cfg(feature = "native")]
    Working,
    Failed(&'a str),
    Done(&'a Made),
}

/// The words beside an exported file: what it is of, what is not in it, and
/// that it stays with its maker when it has the disc in it.
pub(crate) fn record(map: &str, made: &Made) -> String {
    let mut out = format!("{map}, for Halo 2 on the original Xbox. Made with {}.\n\nRoom\n", crate::product!());
    for g in &made.check.gauges {
        let _ = writeln!(out, "  {}: {}", g.what, g.told());
    }
    out.push_str("\nWhat is not in it as it is in the project\n");
    if made.check.rows.is_empty() {
        out.push_str("  Nothing: all of it is there.\n");
    }
    for line in made.check.lines() {
        let _ = writeln!(out, "  {line}");
    }
    if made.of_disc {
        let _ = write!(
            out,
            "\n{}\nThe map holds geometry of its maker's own disc. It goes to their own Xbox and to nobody else: File > Share map makes what others build from their own disc.\n",
            disc_mark::WORDS
        );
    }
    out
}

/// The file's name for the export of `map`, beside one for this game.
pub(crate) fn save_name(map: &str) -> String {
    format!("{map}_xbox.map")
}
