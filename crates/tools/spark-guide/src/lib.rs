//! What Guilty Spark says in ick and when (docs/apps/studio/spark.md). All
//! his words are in [`lines`], for the owner to read and change. The rest
//! decides: when a hint may come ([`pace`]), what the controls on screen are
//! called ([`look`]), where his answers come from ([`meet`]) and
//! where somebody is in a guided walk ([`steps`]). What the guide has on a
//! question is found by `app::guide` of ick. Nothing here knows a window.

pub mod lines;
pub mod look;
pub mod meet;
pub mod pace;
pub mod steps;

/// The longest thing he says at once, in letters: three lines of his box.
pub const LONGEST: usize = 170;

/// `text` cut where `**` turns bold on and off, bold or not.
pub fn runs(text: &str) -> impl Iterator<Item = (&str, bool)> {
    text.split("**").enumerate().map(|(i, part)| (part, i % 2 == 1)).filter(|(part, _)| !part.is_empty())
}

/// `text` with no marks in it.
pub fn plain(text: &str) -> String {
    text.replace("**", "")
}
