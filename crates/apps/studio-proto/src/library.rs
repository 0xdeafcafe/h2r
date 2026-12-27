//! The pages an AI can read about Studio: the guide, the formats of the
//! game's files and the skills (docs/apps/studio/agent-api/studio-tools.md,
//! "Pages"). The program that holds them hands them over once
//! ([`install`]), so an edit of a page builds that program alone and not
//! every crate that names a method.

use std::sync::OnceLock;

/// One page.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    /// `guide/level`, `formats/tags/objects`, `skills/h2-rules`.
    pub id: &'static str,
    /// Markdown.
    pub text: &'static str,
}

static PAGES: OnceLock<Vec<Page>> = OnceLock::new();

/// Hands over the pages. The first time counts.
pub fn install(pages: impl IntoIterator<Item = Page>) {
    let _ = PAGES.set(pages.into_iter().collect());
}

/// Every page, in the order they were given; none in a program that holds
/// none.
pub fn pages() -> &'static [Page] {
    PAGES.get().map_or(&[], Vec::as_slice)
}

/// The page of that id.
pub fn page(id: &str) -> Option<&'static Page> {
    pages().iter().find(|page| page.id == id)
}

impl Page {
    /// The front matter's lines, and the text after it.
    fn parts(&self) -> (&'static str, &'static str) {
        self.text.strip_prefix("---\n").and_then(|rest| rest.split_once("\n---\n")).unwrap_or(("", self.text))
    }

    /// Its first heading, else its id.
    pub fn title(&self) -> &'static str {
        self.parts().1.lines().find_map(|line| line.strip_prefix("# ")).map_or(self.id, str::trim)
    }

    /// What it is about, in a line: a skill's own description, else its
    /// first words.
    pub fn about(&self) -> &'static str {
        let (front, text) = self.parts();
        if let Some(about) = front.lines().find_map(|line| line.strip_prefix("description:")) {
            return about.trim();
        }
        text.lines().map(str::trim).find(|line| !line.is_empty() && !line.starts_with(['#', '|', '`', '<', '!'])).unwrap_or("")
    }

    /// `most` characters of the text from character `from`, and where the
    /// next part starts. It ends at the end of a line where it can.
    pub fn part(&self, from: usize, most: usize) -> (String, Option<usize>) {
        let rest: String = self.text.chars().skip(from).take(most).collect();
        let taken = rest.chars().count();
        if taken < most {
            return (rest, None);
        }
        let cut = rest.rfind('\n').filter(|at| *at > 0).map_or(rest.len(), |at| at + 1);
        let part = rest[..cut].to_owned();
        let next = from + part.chars().count();
        (part, Some(next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKILL: Page = Page { id: "skills/x", text: "---\nname: x\ndescription: Use it for y.\n---\n\n# How to x\n\nFirst words.\nMore.\n" };
    const PLAIN: Page = Page { id: "formats/z", text: "| a table |\n\nWhat z is.\n" };

    #[test]
    fn a_page_says_what_it_is() {
        assert_eq!((SKILL.title(), SKILL.about()), ("How to x", "Use it for y."));
        assert_eq!((PLAIN.title(), PLAIN.about()), ("formats/z", "What z is."));
    }

    #[test]
    fn a_long_page_is_read_in_parts_that_end_with_a_line() {
        let page = Page { id: "p", text: "one\ntwo\nthree\n" };
        let (first, next) = page.part(0, 6);
        assert_eq!((first.as_str(), next), ("one\n", Some(4)));
        let (second, next) = page.part(4, 6);
        assert_eq!((second.as_str(), next), ("two\n", Some(8)));
        assert_eq!(page.part(8, 100), ("three\n".to_owned(), None));
        assert_eq!(page.part(99, 10), (String::new(), None));
        // A line longer than a part is cut where the part ends.
        assert_eq!(Page { id: "p", text: "abcdef" }.part(0, 3), ("abc".to_owned(), Some(3)));
    }
}
