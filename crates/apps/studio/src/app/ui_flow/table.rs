//! The two tables of links, as their heads describe them.

use std::sync::LazyLock;

use super::{How, Kind, Screen, area};

const GAME: &str = include_str!("game.flow");
const OURS: &str = include_str!("ours.flow");

/// A link as a table has it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    pub from: String,
    pub press: String,
    pub row: Option<String>,
    pub words: String,
    pub to: String,
    pub how: How,
    pub at: String,
    /// A line of the file, for one of ours.
    pub note: String,
}

#[derive(Debug, Default)]
pub(super) struct Table {
    pub screens: Vec<Screen>,
    pub links: Vec<Row>,
    /// What a name starts with, and the area it is in.
    areas: Vec<(String, usize)>,
}

impl Table {
    /// The area of our screen `name`: the longest start that fits.
    pub(super) fn area(&self, name: &str) -> usize {
        let fits = self.areas.iter().filter(|(start, _)| name.starts_with(start.as_str()));
        fits.max_by_key(|(start, _)| start.len()).map_or_else(|| area("other"), |(_, a)| *a)
    }
}

/// The columns of a line, `most` at the most: the last keeps what is left.
fn columns(line: &str, most: usize) -> Vec<&str> {
    line.splitn(most, '|').map(str::trim).collect()
}

fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.lines().filter(|l| !l.is_empty() && !l.starts_with('#'))
}

fn kind_of(words: &str) -> Result<Kind, String> {
    Ok(match words {
        "screen" => Kind::Screen,
        "dialog" => Kind::Dialog,
        "overlay" => Kind::Overlay,
        "pause" => Kind::Pause,
        "place" => Kind::Place,
        _ => return Err(format!("no kind {words:?}")),
    })
}

/// The line, or what is wrong with it.
fn game_line(line: &str, table: &mut Table) -> Result<(), String> {
    match columns(line, 10)[..] {
        ["screen", id, tag, kind, place, name] => {
            let kind = kind_of(kind).map_err(|why| format!("{line}: {why}"))?;
            let tag = (!tag.is_empty()).then(|| tag.to_owned());
            table.screens.push(Screen { id: id.to_owned(), name: name.to_owned(), kind, area: area(place), tag, file: true });
        }
        ["link", from, press, row, words, string, to, how, at, note] => {
            let how = match how {
                "code" => How::Code,
                "tag" => How::Tag,
                "guess" => How::Guess,
                _ => return Err(format!("{line}: no such way to know it as {how:?}")),
            };
            let note = match (note, string) {
                (note, "") => note.to_owned(),
                ("", string) => format!("words {string}"),
                (note, string) => format!("{note}; words {string}"),
            };
            table.links.push(Row { from: from.to_owned(), press: press.to_owned(), row: (!row.is_empty()).then(|| format!("row.{row}")), words: words.to_owned(), to: to.to_owned(), how, at: at.to_owned(), note });
        }
        _ => return Err(format!("{line}: not a screen and not a link")),
    }
    Ok(())
}

fn our_line(line: &str, table: &mut Table) -> Result<(), String> {
    match columns(line, 7)[..] {
        ["area", start, place] => table.areas.push((start.to_owned(), area(place))),
        ["screen", id, kind, place, name] => {
            let kind = kind_of(kind).map_err(|why| format!("{line}: {why}"))?;
            table.screens.push(Screen { id: id.to_owned(), name: name.to_owned(), kind, area: area(place), tag: None, file: false });
        }
        ["link", from, press, words, to, file, proof] => table.links.push(Row { from: from.to_owned(), press: press.to_owned(), row: None, words: words.to_owned(), to: to.to_owned(), how: How::Rust, at: file.to_owned(), note: proof.to_owned() }),
        _ => return Err(format!("{line}: not an area, a screen or a link")),
    }
    Ok(())
}

/// A line that is wrong is left out, and a test says so.
fn read(text: &str, take: fn(&str, &mut Table) -> Result<(), String>) -> Table {
    let mut table = Table::default();
    for line in lines(text) {
        if let Err(why) = take(line, &mut table) {
            debug_assert!(false, "{why}");
        }
    }
    table
}

pub(super) fn game() -> &'static Table {
    static TABLE: LazyLock<Table> = LazyLock::new(|| read(GAME, game_line));
    &TABLE
}

pub(super) fn ours() -> &'static Table {
    static TABLE: LazyLock<Table> = LazyLock::new(|| read(OURS, our_line));
    &TABLE
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_line_of_both_tables_is_read() {
        for (text, take) in [(GAME, game_line as fn(&str, &mut Table) -> Result<(), String>), (OURS, our_line)] {
            let mut table = Table::default();
            let bad: Vec<String> = lines(text).filter_map(|l| take(l, &mut table).err()).collect();
            assert!(bad.is_empty(), "{bad:#?}");
            assert!(table.links.len() > 50);
        }
    }

    #[test]
    fn the_games_screens_are_each_there_once_and_every_link_ends_on_one() {
        let table = game();
        let ids: BTreeSet<&str> = table.screens.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids.len(), table.screens.len());
        let tags: BTreeSet<&str> = table.screens.iter().filter_map(|s| s.tag.as_deref()).collect();
        assert_eq!(tags.len(), table.screens.iter().filter(|s| s.kind != Kind::Place).count(), "a tag for each");
        for l in &table.links {
            assert!(l.from == "*" || ids.contains(l.from.as_str()), "{}", l.from);
            assert!(matches!(l.to.as_str(), "back" | "stays" | "?") || ids.contains(l.to.as_str()), "{} goes to {}", l.from, l.to);
            assert!(l.how != How::Code || l.at.starts_with("0x"), "{} {}: read in code, so it has an address", l.from, l.words);
            assert!(l.how != How::Guess || !l.note.is_empty(), "{} {}: assumed, so it says why", l.from, l.words);
        }
    }

    /// The line beside each link of ours is the proof of it. When this fails
    /// the code has moved: read it again and write the link anew.
    #[cfg(feature = "native")]
    #[test]
    fn what_our_rust_opens_is_still_in_the_file_it_was_read_in() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let mut gone = Vec::new();
        for l in &ours().links {
            let text = std::fs::read_to_string(root.join(&l.at)).unwrap_or_default();
            if !text.lines().any(|line| line.trim() == l.note) {
                gone.push(format!("{} to {}: {} has no line `{}`", l.from, l.to, l.at, l.note));
            }
        }
        assert!(gone.is_empty(), "{gone:#?}");
    }
}
