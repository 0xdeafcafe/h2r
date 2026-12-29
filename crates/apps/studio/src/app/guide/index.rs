//! What the search finds ([`super::search`]): every sentence of the guide's
//! pages, and for Guilty Spark every feature of `assets/guide/features.toml`
//! and every walk he leads somebody through. It is put together once.

use std::sync::LazyLock;

#[cfg(feature = "native")]
use super::Text;
use super::search::{Does, Entry, Index, Kind};
use super::{Address, KEYS, KIND, Line, START, Section, TEXTS, TOPICS};

static INDEX: LazyLock<Index> = LazyLock::new(|| {
    let mut all = Vec::new();
    pages(&mut all);
    #[cfg(feature = "native")]
    {
        features(&mut all);
        walks(&mut all);
    }
    Index::new(all)
});

/// Has it put together away from the window, before the first question.
#[cfg(feature = "native")]
pub(crate) fn ready() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // Without a thread the first question puts it together.
        let _ = std::thread::Builder::new().name("studio-guide-search".into()).spawn(|| {
            LazyLock::force(&INDEX);
        });
    });
}

/// The pages of the guide that have every word of `typed`.
pub fn saying(typed: &str) -> Vec<&'static str> {
    INDEX.saying(typed)
}

/// The letters of a sentence that a row of an answer shows.
#[cfg(feature = "native")]
const LINE: usize = 90;

/// What the guide has on a question: a row of the answer.
#[cfg(feature = "native")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    pub title: String,
    /// The sentence that matched.
    pub said: String,
    pub does: Does,
}

/// The best few that answer `question`, the best first.
#[cfg(feature = "native")]
pub(crate) fn answers(question: &str) -> Vec<Hit> {
    let found = INDEX.answers(question, 5);
    found.into_iter().map(|e| Hit { title: e.title.clone(), said: super::search::short(&e.line, LINE), does: e.does }).collect()
}

/// The letters of the guide that go with a question to an AI.
#[cfg(feature = "native")]
const TOLD: usize = 3600;

/// What the guide has on `question`, in full, for an AI that answers from it:
/// the sections and walks [`answers`] lists, the best first.
#[cfg(feature = "native")]
pub(crate) fn told(question: &str) -> String {
    let mut out = String::new();
    let mut had = Vec::new();
    for hit in answers(question).into_iter().take(3) {
        if had.contains(&hit.does) {
            continue;
        }
        let part = match hit.does {
            Does::Walk(id) => spark_guide::lines::walk(id).map(|walk| {
                let steps = walk.steps.iter().map(|s| format!("- {} | {} | done_when {}", s.control, s.words, s.done));
                format!("Steps for: {}\n{}", walk.title, steps.collect::<Vec<_>>().join("\n"))
            }),
            Does::Page { page, section } => super::read(page).map(|text| match section.and_then(|n| text.sections.get(n)) {
                Some(section) => format!("{} > {}\n{}", text.title, section.title, words(section)),
                None => format!("{}\n{}", text.title, text.lead),
            }),
        };
        had.push(hit.does);
        let Some(part) = part else { continue };
        if out.len() + part.len() > TOLD {
            // A long one is cut only when there is nothing else.
            if out.is_empty() {
                out = super::search::short(&part, TOLD);
            }
            continue;
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&part);
    }
    out
}

/// `line`, cut at a word when it is longer than `most` letters.
#[cfg(feature = "native")]
pub(crate) fn short(line: &str, most: usize) -> String {
    super::search::short(line, most)
}

/// A section as plain lines.
#[cfg(feature = "native")]
fn words(section: &Section) -> String {
    let line = |l: &Line| match l {
        Line::Words(words) => (*words).to_owned(),
        Line::Point(words) => format!("- {words}"),
        Line::Named { name, about } | Line::Step { name, about } => format!("- {name}: {about}"),
    };
    section.lines.iter().map(line).collect::<Vec<_>>().join("\n")
}

/// A section's part of an address: `what-a-weapon-fires`.
fn slug(title: &str) -> String {
    let words: Vec<String> = title.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    words.join("-")
}

/// Where `page` is opened at its `section`, for [`App::open_guide`].
///
/// [`App::open_guide`]: crate::App::open_guide
#[cfg(feature = "native")]
pub(crate) fn way(page: &str, section: Option<usize>) -> String {
    match section.and_then(|n| super::read(page)?.sections.get(n)) {
        Some(section) => format!("{page}/{}", slug(section.title)),
        None => page.to_owned(),
    }
}

/// The section of its page that `address` names, by its number.
pub fn section_at(address: &Address) -> Option<usize> {
    let Address::Other { kind, rest } = address else { return None };
    let (page, asked) = rest.split_once('/').filter(|_| kind == KIND)?;
    super::read(page)?.sections.iter().position(|s| slug(s.title) == asked)
}

/// The sentences of `text`, with no full stop. One whose marks go over its
/// end is left with the next.
fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    for (at, _) in text.match_indices(' ') {
        let said = &text[from..at];
        let whole = ['*', '`'].iter().all(|mark| said.matches(*mark).count() % 2 == 0);
        if whole && said.ends_with(['.', '!', '?']) {
            out.push(said);
            from = at + 1;
        }
    }
    out.push(&text[from..]);
    out.retain(|said| !said.trim().is_empty());
    out.into_iter().map(|said| if said.ends_with("...") { said } else { said.strip_suffix('.').unwrap_or(said) }).collect()
}

/// `title` after a colon: its first letter small, but for `HUD` and `X`.
fn after(title: &str) -> String {
    let mut letters = title.chars();
    match (letters.next(), letters.clone().next()) {
        (Some(first), Some(next)) if !next.is_uppercase() => first.to_lowercase().chain(letters).collect(),
        _ => title.to_owned(),
    }
}

fn entry(kind: Kind, title: &str, line: &str, does: Does) -> Entry {
    Entry { kind, title: title.to_owned(), line: line.to_owned(), also: String::new(), later: false, does }
}

/// Each sentence of `text` under `title`. The first begins with `name`
/// where the title does not have it.
fn say(all: &mut Vec<Entry>, title: &str, name: &str, text: &str, does: Does) {
    for (n, said) in sentences(text).into_iter().enumerate() {
        let line = if n == 0 && !name.is_empty() { format!("{name}: {said}") } else { said.to_owned() };
        let also = if n == 0 { String::new() } else { name.to_owned() };
        all.push(Entry { also, later: n > 0, ..entry(Kind::Page, title, &line, does) });
    }
}

/// The headings many pages have say nothing of what is under them.
fn common(section: &Section) -> bool {
    TEXTS.iter().filter_map(|(id, ..)| super::read(id)).filter(|page| page.sections.iter().any(|s| s.title == section.title)).count() > 2
}

fn pages(all: &mut Vec<Entry>) {
    let whole = |page| Does::Page { page, section: None };
    say(all, super::title(START), "", "First steps, and what you can make", whole(START));
    say(all, super::title(KEYS), "", "Every key, and where it works", whole(KEYS));
    for topic in &TOPICS {
        for said in [topic.about, topic.line, topic.lead].into_iter().chain(topic.steps) {
            say(all, topic.name, "", said, whole(topic.page));
        }
    }
    for &(id, ..) in TEXTS {
        let Some(page) = super::read(id) else { continue };
        say(all, page.title, "", page.lead, whole(id));
        for (n, section) in page.sections.iter().enumerate() {
            let does = Does::Page { page: id, section: Some(n) };
            let common = common(section);
            let headed = format!("{}: {}", page.title, after(section.title));
            for line in &section.lines {
                match *line {
                    Line::Words(said) | Line::Point(said) => say(all, &headed, "", said, does),
                    Line::Named { name, about } | Line::Step { name, about } if common => say(all, &format!("{}: {}", page.title, after(name)), "", about, does),
                    Line::Named { name, about } | Line::Step { name, about } => say(all, &headed, name, about, does),
                }
            }
        }
    }
}

/// Where `page` tells of `name`, by a line of its own or in the words.
#[cfg(feature = "native")]
fn tells(page: &Text, name: &str) -> Option<usize> {
    let marked = format!("*{name}*");
    let its_own = |line: &Line| matches!(line, Line::Named { name: had, .. } | Line::Step { name: had, .. } if had.eq_ignore_ascii_case(name));
    let in_words = |line: &Line| match line {
        Line::Words(said) | Line::Point(said) | Line::Named { about: said, .. } | Line::Step { about: said, .. } => said.contains(&marked),
    };
    let headed = page.sections.iter().position(|s| s.title.eq_ignore_ascii_case(name));
    headed
        .or_else(|| page.sections.iter().position(|s| s.lines.iter().any(its_own)))
        .or_else(|| page.sections.iter().position(|s| s.lines.iter().any(in_words)))
}

/// What `key` is on a line of `features.toml`, which has a feature on each.
#[cfg(feature = "native")]
fn quoted<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = line.split_once(&format!("{key} = \""))?;
    rest.split('"').next()
}

#[cfg(feature = "native")]
fn features(all: &mut Vec<Entry>) {
    let (mut editor, mut guide) = ("", None);
    for line in include_str!("../../../assets/guide/features.toml").lines() {
        if line.starts_with("name = ") {
            (editor, guide) = (quoted(line, "name").unwrap_or_default(), None);
        } else if line.starts_with("guide = ") {
            guide = quoted(line, "guide").and_then(super::known);
        } else if let (Some(name), Some(is)) = (quoted(line, "{ name"), quoted(line, " is")) {
            // Of an editor with no page, the page that tells of it.
            let page = guide.or_else(|| TEXTS.iter().map(|(id, ..)| *id).find(|id| super::read(id).is_some_and(|page| tells(page, name).is_some())));
            let page = page.unwrap_or(START);
            let does = Does::Page { page, section: super::read(page).and_then(|page| tells(page, name)) };
            for (n, said) in sentences(is).into_iter().enumerate() {
                all.push(Entry { also: editor.to_owned(), later: n > 0, ..entry(Kind::Feature, name, said, does) });
            }
        }
    }
}

#[cfg(feature = "native")]
fn walks(all: &mut Vec<Entry>) {
    for walk in &spark_guide::lines::WALKS {
        all.push(Entry { also: walk.asked.to_owned(), ..entry(Kind::Walk, walk.title, walk.is, Does::Walk(walk.id)) });
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    fn titles(question: &str) -> Vec<String> {
        answers(question).into_iter().map(|hit| hit.title).collect()
    }

    fn first(question: &str) -> Option<Does> {
        answers(question).first().map(|hit| hit.does)
    }

    #[test]
    fn people_find_a_walk_with_their_own_words() {
        for (asked, id) in [
            ("how do i make my snipr fire rokets", "fire"),
            ("How do I make my sniper rifle fire rockets?", "fire"),
            ("play on my phone", "device"),
            ("How do I play this on my phone?", "device"),
            ("play on my iPhone", "device"),
            ("How do I put a warthog down?", "vehicle"),
            ("make a hill", "hill"),
            ("raising the terrain", "hill"),
            ("start a new level", "new-level"),
            ("make the battle rifle stronger", "damage"),
            ("change a weapon's damage", "damage"),
            ("how do i copy a gun", "copy"),
            ("add some grunts", "squad"),
            ("record a sound", "sound"),
            ("how can I publish it", "publish"),
            ("paint grass", "paint"),
            ("make it sunset", "sky"),
            ("Play my level", "play"),
        ] {
            assert_eq!(first(asked), Some(Does::Walk(id)), "{asked}: {:?}", titles(asked));
        }
        // More than the one, where more than one is about it.
        assert!(titles("how do i make my snipr fire rokets").contains(&"Copy a weapon".to_owned()));
        let night = titles("rainy night");
        assert!(["Night", "Rain, snow and ash"].iter().all(|wants| night.iter().any(|had| had == wants)), "{night:?}");
    }

    #[test]
    fn what_the_guide_does_not_say_finds_nothing() {
        for asked in ["", "how do I", "what is the meaning of the ring", "flurble gazork", "asdf qwer zxcv", "best pizza in town", "who are you"] {
            assert_eq!(titles(asked), Vec::<String>::new(), "{asked}");
        }
    }

    #[test]
    fn each_answer_is_a_few_words_and_leads_somewhere() {
        for asked in ["fog", "undo", "make water", "xbox", "where is the libary", "a new cinematic", "settings", "rainy night", "tabs"] {
            let hits = answers(asked);
            assert!((1..=5).contains(&hits.len()), "{asked}");
            for hit in hits {
                assert!(!hit.title.is_empty() && !hit.said.is_empty() && hit.said.chars().count() <= LINE + 1, "{hit:?}");
                if let Does::Page { page, section } = hit.does {
                    let way = way(page, section);
                    let address = super::super::address(&format!("{KIND}:{way}")).unwrap_or_else(|| panic!("{way} is no page"));
                    assert_eq!(section_at(&address), section, "{way}");
                }
            }
        }
    }

    #[test]
    fn every_feature_is_read() {
        let mut all = Vec::new();
        features(&mut all);
        let listed = include_str!("../../../assets/guide/features.toml").lines().filter(|l| l.trim_start().starts_with("{ name")).count();
        assert_eq!(all.iter().filter(|e| !e.later).count(), listed);
        assert!(all.iter().all(|e| !e.title.is_empty() && !e.line.is_empty() && !e.also.is_empty()));
    }

    #[test]
    fn a_section_is_gone_to_by_its_heading() {
        let hit = answers("what a weapon fires").into_iter().find(|hit| hit.title == "Tags: what a weapon fires").expect("its section");
        let Does::Page { page, section } = hit.does else { panic!("{hit:?}") };
        assert_eq!(way(page, section), "tags/what-a-weapon-fires");
        assert_eq!(way("tags", None), "tags");
    }

    #[test]
    fn a_text_is_cut_into_its_sentences() {
        assert_eq!(sentences("One. *Two. And* three? File..."), ["One", "*Two. And* three?", "File..."]);
        assert_eq!((after("What is where"), after("HUD"), after("X")), ("what is where".into(), "HUD".into(), "X".into()));
    }
}
