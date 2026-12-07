//! The encyclopedia over invented articles.

use super::markdown::{self, Block};
use super::*;

const ELITE: &str = r#"---
title: Sangheili
faction: covenant
kind: species
summary: The Elites, warriors of the Covenant.
see_also: [prophets]
cards: [plasma-vent]
sources:
  - title: A Talk
    author: A. Person
    date: 2004
    url: https://example.test/talk
  - {title: "A Book: Part 2", author: B. Writer, date: "2005", url: "https://example.test/book"}
---
# Sangheili

They serve the [[prophets]] and fight beside the **Jiralhanae**, see [[unsc|the UNSC]].

## Culture

- Honour in *combat*
- A `code` of duty

| Rank | Armour |
|---|---|
| Minor | [[plate-armour|Blue]] |
"#;

const PROPHETS: &str = "---\ntitle: Prophets\nfaction: covenant\nkind: culture\nsummary: The Hierarchs.\n---\nThey lead. See [[sangheili]].\n";

const UNSC: &str = "---\ntitle: UNSC\nfaction: human\nkind: aesthetic\nsummary: Steel and function.\nsee_also: [sangheili]\n---\n## Look\n\n- Plain **steel** plates, see [[prophets|the other side]]\n- Hazard stripes\n\n## Notes\n\nOther.\n";

fn set() -> Encyclopedia {
    Encyclopedia::from_texts(&[("covenant/sangheili.md", ELITE), ("covenant/prophets.md", PROPHETS), ("human/unsc.md", UNSC)])
}

fn checks(e: &Encyclopedia) -> Vec<(String, &'static str)> {
    e.check(&|c| c == "plasma-vent").into_iter().map(|p| (p.slug, p.check)).collect()
}

#[test]
fn front_matter_reads_lists_maps_and_sources() {
    let a = Article::parse("covenant/sangheili.md", ELITE).unwrap();
    assert_eq!((a.slug.as_str(), a.faction.as_str(), a.kind.as_str()), ("sangheili", "covenant", "species"));
    assert_eq!(a.see_also, ["prophets"]);
    assert_eq!(a.cards, ["plasma-vent"]);
    assert_eq!(a.sources.len(), 2);
    assert_eq!(a.sources[0], Source { title: "A Talk".into(), author: "A. Person".into(), date: "2004".into(), url: "https://example.test/talk".into() });
    assert_eq!(a.sources[1].title, "A Book: Part 2");
    assert_eq!(a.sources[1].date, "2005");
    assert!(a.body.starts_with("# Sangheili"));
}

#[test]
fn front_matter_reads_block_lists_and_folded_summaries() {
    let src = "---\ntitle: T\nfaction: human\nkind: event\nsummary: >-\n  one line\n  folded\nsee_also:\n  - a\n  - b\ncards: []\nsources:\nextra: x\n---\nBody\n";
    let a = Article::parse("human/t.md", src).unwrap();
    assert_eq!(a.summary, "one line folded");
    assert_eq!(a.see_also, ["a", "b"]);
    assert!(a.cards.is_empty() && a.sources.is_empty());
    assert_eq!(a.unknown_keys, ["extra"]);
    assert_eq!(a.body, "Body");
}

#[test]
fn a_file_without_front_matter_does_not_read() {
    assert!(Article::parse("human/x.md", "# Just text\n").is_err());
    assert!(Article::parse("human/x.md", "---\ntitle: x\n").is_err());
    let e = Encyclopedia::from_texts(&[("human/x.md", "no front matter")]);
    assert!(e.articles.is_empty());
    assert_eq!(e.unreadable[0].path, "human/x.md");
    assert_eq!(e.check(&|_| true)[0].check, "unreadable");
}

#[test]
fn the_slug_is_the_file_name_unless_the_front_matter_says_so() {
    let src = "---\ntitle: T\nslug: other\nfaction: human\nkind: event\nsummary: s\n---\nB\n";
    let a = Article::parse("human/t.md", src).unwrap();
    assert_eq!((a.slug.as_str(), a.file.as_str()), ("other", "t"));
}

#[test]
fn links_are_read_with_and_without_text_and_not_inside_code() {
    let md = "A [[one]] and [[two|Two]] and `[[no]]`\n\n```\n[[fenced]]\n```\n\n- [[three]]\n";
    assert_eq!(markdown::links(md), ["one", "two", "three"]);
    let spans = markdown::inline("**See** [[two|Two]], [[one]]");
    assert!(spans[0].bold && spans[0].text == "See");
    assert_eq!((spans[2].link.as_deref(), spans[2].text.as_str()), (Some("two"), "Two"));
    assert_eq!((spans[4].link.as_deref(), spans[4].text.as_str(), spans[4].plain()), (Some("one"), "", "one"));
}

#[test]
fn the_body_reads_as_blocks() {
    let blocks = markdown::parse(&Article::parse("covenant/sangheili.md", ELITE).unwrap().body);
    assert!(matches!(&blocks[0], Block::Heading { level: 1, .. }));
    assert!(matches!(&blocks[1], Block::Para(s) if s.iter().any(|s| s.link.as_deref() == Some("unsc") && s.text == "the UNSC")));
    assert!(matches!(&blocks[2], Block::Heading { level: 2, .. }));
    let Block::List { ordered: false, items } = &blocks[3] else { panic!("{blocks:?}") };
    assert_eq!(items.len(), 2);
    assert!(items[0][1].italic && items[1][1].code);
    let Block::Table { head, rows } = &blocks[4] else { panic!("{blocks:?}") };
    assert_eq!((head.len(), rows.len(), rows[0].len()), (2, 1, 2));
    assert_eq!(rows[0][1][0].link.as_deref(), Some("plate-armour"));
}

#[test]
fn the_look_section_stops_at_the_next_heading() {
    let a = Article::parse("human/unsc.md", UNSC).unwrap();
    assert_eq!(a.look(), ["- Plain steel plates, see the other side", "- Hazard stripes"]);
    assert!(Article::parse("covenant/prophets.md", PROPHETS).unwrap().look().is_empty());
}

#[test]
fn links_resolve_and_backlinks_include_see_also() {
    let e = set();
    let elite = e.get("sangheili").unwrap();
    let links = e.links(elite);
    let names: Vec<(&str, bool)> = links.iter().map(|l| (l.slug.as_str(), l.resolved)).collect();
    assert_eq!(names, [("prophets", true), ("unsc", true), ("plate-armour", false)]);
    assert_eq!(links[0].title, "Prophets");
    let from: Vec<&str> = e.backlinks("sangheili").iter().map(|a| a.slug.as_str()).collect();
    assert_eq!(from, ["prophets", "unsc"]);
    assert!(e.backlinks("unsc").iter().any(|a| a.slug == "sangheili"));
}

#[test]
fn the_list_filters_by_faction_kind_and_every_word() {
    let e = set();
    let slugs = |v: Vec<&Article>| v.iter().map(|a| a.slug.clone()).collect::<Vec<_>>();
    assert_eq!(slugs(e.list(None, None, None)), ["prophets", "sangheili", "unsc"]);
    assert_eq!(slugs(e.list(Some("human"), None, None)), ["unsc"]);
    assert_eq!(slugs(e.list(None, Some("species"), None)), ["sangheili"]);
    assert_eq!(slugs(e.list(None, None, Some("HONOUR combat"))), ["sangheili"]);
    assert!(e.list(None, None, Some("honour steel")).is_empty());
}

#[test]
fn the_check_names_each_fault() {
    let e = set();
    // sangheili links to a missing article; nothing else is wrong.
    assert_eq!(checks(&e), [("sangheili".to_owned(), "broken-link")]);

    let bad = Encyclopedia::from_texts(&[
        ("human/a.md", "---\ntitle: A\nfaction: human\nkind: gadget\nsummary: s\nsee_also: [nowhere]\ncards: [nope]\n---\n[[b]]\n"),
        ("human/b.md", "---\ntitle: B\nslug: bee\nfaction: covenant\nkind: aesthetic\nsummary:\nmood: x\n---\nNo look.\n"),
        ("covenant/dup.md", "---\ntitle: D\nfaction: covenant\nkind: event\nsummary: s\n---\n"),
        ("flood/dup.md", "---\ntitle: D\nfaction: flood\nkind: event\nsummary: s\n---\n"),
        ("human/c.md", "---\ntitle: C\nfaction: mars\nkind: event\nsummary: s\n---\n"),
    ]);
    let got = checks(&bad);
    let has = |slug: &str, check: &str| got.iter().any(|(s, c)| s == slug && *c == check);
    assert!(has("a", "unknown-kind") && has("a", "broken-link") && has("a", "unknown-card"));
    assert!(has("bee", "slug-file") && has("bee", "missing-summary") && has("bee", "faction-folder"));
    assert!(has("bee", "unknown-field") && has("bee", "missing-look"));
    assert!(has("dup", "duplicate-slug"));
    assert!(has("c", "unknown-faction"));
    // The one broken [[b]] link is an article by file, not by slug.
    assert_eq!(got.iter().filter(|(s, c)| s == "a" && *c == "broken-link").count(), 2);
}

#[test]
fn a_missing_directory_is_an_empty_encyclopedia() {
    let e = Encyclopedia::load(Path::new("/no/such/encyclopedia"));
    assert!(e.articles.is_empty() && e.unreadable.is_empty());
}

#[test]
fn load_reads_folders_of_markdown() {
    let dir = std::env::temp_dir().join(format!("h2-encyclopedia-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("human")).unwrap();
    std::fs::write(dir.join("human/unsc.md"), UNSC).unwrap();
    std::fs::write(dir.join("human/notes.txt"), "x").unwrap();
    std::fs::write(dir.join("README.md"), "# not an article").unwrap();
    let e = Encyclopedia::load(&dir);
    std::fs::remove_dir_all(&dir).ok();
    assert_eq!(e.articles.len(), 1);
    assert_eq!(e.articles[0].path, "human/unsc.md");
    assert!(e.unreadable.is_empty());
}

#[test]
fn a_brief_carries_look_rules_after_the_cards() {
    use crate::brief::{self, Ask, Brief, For, Look};
    let e = set();
    let text = |slug: &str| e.get(slug).map_or_else(|| Err(format!("no article {slug}")), Article::look_text);
    let mut ask = Ask::new(For::Image);
    ask.articles = ["unsc", "prophets", "nowhere"].map(|s| Look { slug: s.to_owned(), text: text(s) }).into();
    ask.articles.push(Look { slug: "big".into(), text: Ok("x".repeat(2000)) });
    let loaded = crate::Loaded::default();
    let b = brief::cut(&loaded, &|_| None, &ask);
    assert_eq!(b.articles, ["unsc"]);
    assert_eq!(b.text, "UNSC (human aesthetic, look):\n- Plain steel plates, see the other side\n- Hazard stripes");
    let why: Vec<(&str, &str)> = b.dropped.iter().map(|d| (d.id.as_str(), d.why.as_str())).collect();
    assert_eq!(why[0], ("article:prophets", "prophets has no ## Look section"));
    assert_eq!(why[1], ("article:nowhere", "no article nowhere"));
    assert!(why[2].1.starts_with("over the budget"), "{why:?}");
    assert_eq!(Brief::parse(&b.to_json()).unwrap(), b);
    // A brief with no articles is the bytes it was before articles existed.
    let plain = brief::cut(&loaded, &|_| None, &Ask::new(For::Image));
    assert!(!plain.to_json().contains("articles"));
}
