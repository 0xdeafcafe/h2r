//! The article page (docs/apps/studio/visual-bible.md, "The encyclopedia"):
//! what an `article:<slug>` address opens in the frame. The body's markdown
//! (`reference_kit::encyclopedia::markdown`) is drawn as headings, wrapped
//! paragraphs, lists and tables; each `[[link]]` is a clickable word that
//! opens its article, a broken one is marked. Alongside it: **See also**,
//! **Linked from**, **Cards** and **Sources**.
//!
//! [`words`] and [`wrap`] are the layout, free of the UI so a test can run
//! them over invented spans.

use crate::ui::kit::words;
use std::collections::HashMap;
use std::ops::Range;
use std::time::{Duration, Instant};

use dear_imgui_rs::{MouseCursor, Ui};
use reference_kit::encyclopedia::markdown::{self, Block, Span};
use reference_kit::encyclopedia::{Article, Linked};

use crate::app::App;
use crate::app::reference::state_name;
use crate::theme::{self, Fonts};
use crate::ui::kit::tips;
use crate::ui::states;

/// How old a page's read may be before the page reads again.
const FRESH: Duration = Duration::from_secs(2);

/// Indent of a list item, points.
const INDENT: f32 = crate::ui::kit::tokens::size::INDENT;

/// A word of a paragraph with its look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    /// The article it opens.
    pub link: Option<String>,
    /// A link to no article.
    pub broken: bool,
    /// No space between this word and the one before (punctuation after a
    /// link, a span that begins mid-word).
    pub glue: bool,
}

/// The words of `spans`. `title_of` gives an article's title, or `None`
/// when no article has the slug: a `[[slug]]` shows the title, a broken one
/// its slug.
pub fn words(spans: &[Span], title_of: &dyn Fn(&str) -> Option<String>) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let mut after_space = true;
    for s in spans {
        let (text, broken) = match &s.link {
            Some(slug) => {
                let title = title_of(slug);
                let text = if s.text.is_empty() { title.clone().unwrap_or_else(|| slug.clone()) } else { s.text.clone() };
                (text, title.is_none())
            }
            None => (s.text.clone(), false),
        };
        let lead = text.starts_with(char::is_whitespace);
        for (n, w) in text.split_whitespace().enumerate() {
            out.push(Word {
                text: w.to_owned(),
                bold: s.bold,
                italic: s.italic,
                code: s.code,
                link: s.link.clone(),
                broken,
                glue: n == 0 && !lead && !after_space && !out.is_empty(),
            });
        }
        if !text.is_empty() {
            after_space = text.ends_with(char::is_whitespace);
        }
    }
    out
}

/// The lines `words` break into at `width`: each a range of words. `space`
/// is the gap between words and `measure` a word's width. A glued word
/// stays with the one before it.
pub fn wrap(words: &[Word], width: f32, space: f32, measure: &dyn Fn(&Word) -> f32) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let (mut start, mut x) = (0, 0.0_f32);
    for (i, w) in words.iter().enumerate() {
        let size = measure(w);
        let gap = if i == start || w.glue { 0.0 } else { space };
        if i > start && !w.glue && x + gap + size > width {
            lines.push(start..i);
            start = i;
            x = size;
        } else {
            x += gap + size;
        }
    }
    if start < words.len() {
        lines.push(start..words.len());
    }
    lines
}

fn font_of<'a>(ui: &'a Ui, fonts: &Fonts, w: &Word) -> Option<dear_imgui_rs::FontStackToken<'a>> {
    if w.code {
        Some(ui.push_font(fonts.code))
    } else if w.bold {
        Some(ui.push_font(fonts.bold))
    } else if w.italic {
        Some(ui.push_font(fonts.medium))
    } else {
        None
    }
}

/// Draws `words` wrapped to the room left; a click on a link word sets
/// `click` to its slug.
fn draw_words(ui: &Ui, fonts: &Fonts, words: &[Word], click: &mut Option<String>) {
    let width = ui.content_region_avail()[0].max(40.0);
    let space = ui.calc_text_size(" ")[0];
    let measure = |w: &Word| {
        let _font = font_of(ui, fonts, w);
        ui.calc_text_size(&w.text)[0]
    };
    for line in wrap(words, width, space, &measure) {
        for i in line.clone() {
            let w = &words[i];
            if i > line.start {
                // The measured article line controls the spacing around punctuation and links.
                ui.same_line_with_spacing(0.0, if w.glue { 0.0 } else { space });
            }
            let _font = font_of(ui, fonts, w);
            let colour = match (&w.link, w.broken) {
                (Some(_), true) => theme::WARN,
                (Some(_), false) => theme::ACCENT,
                (None, _) if w.code => theme::DIM,
                _ => theme::TEXT,
            };
            words::coloured(ui, colour, &w.text);
            let Some(slug) = &w.link else { continue };
            if ui.is_item_hovered() {
                ui.set_mouse_cursor(Some(MouseCursor::Hand));
                tips::says(ui, if w.broken { format!("No article {slug}") } else { format!("Open {slug}") });
            }
            if ui.is_item_clicked() && !w.broken {
                *click = Some(slug.clone());
            }
        }
    }
}

/// One article, read with what the page needs of the rest of the tree.
struct View {
    article: Article,
    blocks: Vec<Block>,
    /// The title of every article the body names, by slug.
    titles: HashMap<String, String>,
    see_also: Vec<Linked>,
    from: Vec<Linked>,
    /// Each cited card, with its name and state when it is a card.
    cards: Vec<(String, Option<(String, &'static str)>)>,
}

impl View {
    fn read(app: &mut App, slug: &str) -> Result<View, String> {
        let (article, titles, see_also, from) = {
            let enc = app.reference.articles();
            let a = enc.get(slug).ok_or_else(|| format!("No article {slug:?}. The encyclopedia is content/reference/encyclopedia/<faction>/<slug>.md"))?;
            let mut titles = HashMap::new();
            for l in enc.links(a) {
                if l.resolved {
                    titles.insert(l.slug, l.title);
                }
            }
            let from = enc.backlinks(slug).iter().map(|b| enc.linked(&b.slug)).collect();
            (a.clone(), titles, enc.see_also(a), from)
        };
        let cards = article
            .cards
            .iter()
            .map(|id| (id.clone(), app.reference.entry(id).map(|e| (e.name().to_owned(), state_name(e.state)))))
            .collect();
        Ok(View { blocks: article.blocks(), article, titles, see_also, from, cards })
    }
}

struct Read {
    slug: String,
    at: Instant,
    rev: u64,
    view: Result<View, String>,
}

/// The article page's UI-only state: the page as last read.
#[derive(Default)]
pub struct ArticleUi {
    read: Option<Read>,
}

/// The words after an article's name: faction and kind.
pub fn subtitle(a: &Article) -> String {
    format!("{} \u{b7} {}", capital(&a.faction), capital(&a.kind))
}

/// `text` with its first letter capital.
pub fn capital(text: &str) -> String {
    let mut c = text.chars();
    c.next().map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

impl ArticleUi {
    /// Reads the page again when it is another article, a change was made,
    /// or the read is old.
    fn load(&mut self, app: &mut App, slug: &str) {
        let rev = app.reference.rev;
        let stale = self.read.as_ref().is_none_or(|r| r.slug != slug || r.rev != rev || r.at.elapsed() > FRESH);
        if stale {
            self.read = Some(Read { slug: slug.to_owned(), at: Instant::now(), rev, view: View::read(app, slug) });
        }
    }

    /// Draw the page of article `slug` in the current window.
    pub fn draw(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts, slug: &str) {
        self.load(app, slug);
        let Some(read) = &self.read else { return };
        let v = match &read.view {
            Ok(v) => v,
            Err(why) => {
                states::failed(ui, "The article", why);
                return;
            }
        };
        let a = &v.article;
        let mut open: Option<String> = None;
        crate::ui::kit::words::title(ui, fonts, a.name());
        crate::ui::kit::words::caption(ui, fonts, &subtitle(a), None);
        if !a.summary.is_empty() {
            let _wrap = ui.push_text_wrap_pos(0.0);
            words::muted(ui, &a.summary);
        }
        ui.spacing();
        let title_of = |s: &str| v.titles.get(s).cloned();
        draw_blocks(ui, fonts, &v.blocks, &a.name().to_ascii_lowercase(), &title_of, &mut open);
        if let Some(slug) = open {
            super::reader::follow(app, "article", slug);
        }
    }

    pub(super) fn details(&mut self, ui: &Ui, app: &mut App, slug: &str) {
        self.load(app, slug);
        let Some(read) = &self.read else { return };
        let Ok(v) = &read.view else { return };
        let (mut open, mut card) = (None, None);
        // Inline links also have focusable rows. Keep only links that
        // do not already have a row in one of the neighbouring lists.
        let mut inline: Vec<_> = v.titles.iter()
            .filter(|(slug, _)| !v.see_also.iter().chain(&v.from).any(|l| l.slug == slug.as_str()))
            .collect();
        inline.sort_by_key(|(slug, title)| (*title, *slug));
        if !inline.is_empty() && crate::ui::kit::disclosure::fold_count(ui, "In this article##article-inline", inline.len(), true) {
            for (slug, title) in inline {
                let id = format!("article-inline-{slug}");
                if crate::ui::kit::row::facts::kv_link(ui, &id, "Article", title) {
                    open = Some(slug.clone());
                }
            }
        }
        see_also(ui, "See also##article-see-also", "article-see", &v.see_also, &mut open);
        see_also(ui, "Linked from##article-from", "article-from", &v.from, &mut open);
        cards(ui, v, &mut card);
        sources(ui, &v.article);
        if let Some(slug) = open {
            super::reader::follow(app, "article", slug);
        } else if let Some(id) = card {
            super::reader::follow(app, "reference", id);
        }
    }
}

fn draw_blocks(
    ui: &Ui,
    fonts: &Fonts,
    blocks: &[Block],
    title: &str,
    title_of: &dyn Fn(&str) -> Option<String>,
    click: &mut Option<String>,
) {
    let mut tables = 0;
    for (n, b) in blocks.iter().enumerate() {
        match b {
            Block::Heading { level, spans } => {
                let text = markdown::plain(spans);
                // The page's own title is not said twice.
                if *level == 1 && n == 0 && text.to_ascii_lowercase() == title {
                    continue;
                }
                match level {
                    1 => crate::ui::kit::words::title(ui, fonts, &text),
                    2 => crate::ui::kit::words::section(ui, &text),
                    _ => {
                        ui.spacing();
                        crate::ui::kit::words::bold_text(ui, fonts, &text);
                    }
                }
            }
            Block::Para(spans) => {
                draw_words(ui, fonts, &words(spans, title_of), click);
                ui.spacing();
            }
            Block::List { ordered, items } => {
                ui.indent_by(INDENT);
                for (i, item) in items.iter().enumerate() {
                    let marker = if *ordered { format!("{}.", i + 1) } else { "\u{2022}".to_owned() };
                    let mut all = vec![Word {
                        text: marker,
                        bold: false,
                        italic: false,
                        code: false,
                        link: None,
                        broken: false,
                        glue: false,
                    }];
                    all.extend(words(item, title_of));
                    draw_words(ui, fonts, &all, click);
                }
                ui.unindent_by(INDENT);
                ui.spacing();
            }
            Block::Table { head, rows } => {
                tables += 1;
                let cols = head.len().max(rows.iter().map(Vec::len).max().unwrap_or(0));
                if cols == 0 {
                    continue;
                }
                if let Some(table) = crate::ui::kit::row::Table::plain(ui, format!("##article-table-{tables}"), cols, [0.0; 2]) {
                    let mut row = |cells: &[Vec<Span>], bold: bool| {
                        table.row(0.0);
                        for c in 0..cols {
                            table.next_cell();
                            let mut w = cells.get(c).map(|s| words(s, title_of)).unwrap_or_default();
                            if bold {
                                w.iter_mut().for_each(|w| w.bold = true);
                            }
                            draw_words(ui, fonts, &w, click);
                        }
                    };
                    if !head.is_empty() {
                        row(head, true);
                    }
                    for r in rows {
                        row(r, false);
                    }
                }
                ui.spacing();
            }
            Block::Code(text) => {
                let _font = ui.push_font(fonts.code);
                words::coloured(ui, theme::DIM, text);
                ui.spacing();
            }
            Block::Rule => ui.separator(),
        }
    }
}

/// **See also** and **Linked from**: each article a row that opens it.
fn see_also(ui: &Ui, label: &str, id: &str, rows: &[Linked], open: &mut Option<String>) {
    if !crate::ui::kit::disclosure::fold_count(ui, label, rows.len(), true) {
        return;
    }
    if rows.is_empty() {
        words::muted(ui, "None");
    }
    for l in rows {
        if !l.resolved {
            crate::ui::kit::row::facts::kv(ui, "No article", &l.slug);
            continue;
        }
        let kind = format!("{} \u{b7} {}", capital(l.faction.as_deref().unwrap_or("")), capital(l.kind.as_deref().unwrap_or("")));
        if crate::ui::kit::row::facts::kv_link(ui, &format!("{id}-{}", l.slug), &kind, &l.title) {
            *open = Some(l.slug.clone());
        }
    }
}

/// **Cards**: the reference cards the article cites, each opening its page.
fn cards(ui: &Ui, v: &View, open: &mut Option<String>) {
    if !crate::ui::kit::disclosure::fold_count(ui, "Cards##article-cards", v.cards.len(), true) {
        return;
    }
    if v.cards.is_empty() {
        words::muted(ui, "The article cites no card");
    }
    for (id, found) in &v.cards {
        match found {
            Some((name, state)) => {
                if crate::ui::kit::row::facts::kv_link(ui, &format!("article-card-{id}"), state, name) {
                    *open = Some(id.clone());
                }
            }
            None => crate::ui::kit::row::facts::kv(ui, id, "no such card"),
        }
    }
}

/// **Sources**: what the article cites; the address is the tooltip.
fn sources(ui: &Ui, a: &Article) {
    if !crate::ui::kit::disclosure::fold_count(ui, "Sources##article-sources", a.sources.len(), false) {
        return;
    }
    if a.sources.is_empty() {
        words::muted(ui, "The article cites no source");
    }
    for s in &a.sources {
        let by = [s.author.as_str(), s.date.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(", ");
        crate::ui::kit::row::facts::kv(ui, &s.title, &by);
        if ui.is_item_hovered() && !s.url.is_empty() {
            tips::says(ui, crate::ui::kit::words::fit(ui, &s.url, 520.0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_kit::encyclopedia::markdown::inline;

    fn titles(s: &str) -> Option<String> {
        (s == "prophets").then(|| "Prophets".to_owned())
    }

    fn texts(w: &[Word]) -> Vec<&str> {
        w.iter().map(|w| w.text.as_str()).collect()
    }

    #[test]
    fn a_link_shows_its_title_and_a_broken_one_its_slug() {
        let w = words(&inline("Led by [[prophets]], not [[ghost]] or [[prophets|the Hierarchs]]."), &titles);
        assert_eq!(texts(&w), ["Led", "by", "Prophets", ",", "not", "ghost", "or", "the", "Hierarchs", "."]);
        assert!(w[2].link.is_some() && !w[2].broken);
        assert!(w[5].broken);
        assert_eq!(w[7].link.as_deref(), Some("prophets"));
        assert!(!w[7].broken);
    }

    #[test]
    fn punctuation_after_a_link_is_glued_and_words_after_a_space_are_not() {
        let w = words(&inline("a [[prophets]], b"), &titles);
        let glue: Vec<bool> = w.iter().map(|w| w.glue).collect();
        assert_eq!(texts(&w), ["a", "Prophets", ",", "b"]);
        assert_eq!(glue, [false, false, true, false]);
        let m = words(&inline("**bold**ish text"), &titles);
        assert_eq!(texts(&m), ["bold", "ish", "text"]);
        assert!(m[0].bold && !m[1].bold && m[1].glue && !m[2].glue);
    }

    #[test]
    fn wrap_breaks_at_the_width_and_keeps_glued_words_with_their_neighbour() {
        let w = words(&inline("aaaa bbbb [[prophets]], cccc"), &titles);
        // Every character is 10 wide, a space 10.
        let measure = |w: &Word| w.text.chars().count() as f32 * 10.0;
        let lines = wrap(&w, 100.0, 10.0, &measure);
        // aaaa bbbb = 90; Prophets (80) breaks to the next line, and the comma stays with it.
        assert_eq!(lines, [0..2, 2..4, 4..5]);
        let one = wrap(&w, 1000.0, 10.0, &measure);
        assert_eq!(one.len(), 1);
        assert_eq!(one[0], 0..5);
        assert!(wrap(&[], 100.0, 10.0, &measure).is_empty());
    }

    #[test]
    fn a_word_wider_than_the_line_has_a_line_of_its_own() {
        let w = words(&inline("a bbbbbbbbbbbbbbbbbbbb c"), &titles);
        let measure = |w: &Word| w.text.chars().count() as f32 * 10.0;
        assert_eq!(wrap(&w, 50.0, 10.0, &measure), [0..1, 1..2, 2..3]);
    }

    #[test]
    fn the_subtitle_names_faction_and_kind() {
        let a = Article::parse("human/unsc.md", "---\ntitle: UNSC\nfaction: human\nkind: aesthetic\nsummary: s\n---\nB\n").unwrap();
        assert_eq!(subtitle(&a), "Human \u{b7} Aesthetic");
        assert_eq!(capital(""), "");
    }

    #[test]
    fn the_page_reads_titles_and_backlinks_from_the_kit() {
        // What `View::read` asks of the tree.
        let e = reference_kit::encyclopedia::Encyclopedia::from_texts(&[
            ("covenant/prophets.md", "---\ntitle: Prophets\nfaction: covenant\nkind: culture\nsummary: s\n---\nSee [[unsc]].\n"),
            ("human/unsc.md", "---\ntitle: UNSC\nfaction: human\nkind: aesthetic\nsummary: s\n---\nBack to [[prophets]].\n"),
        ]);
        assert_eq!(e.linked("unsc").title, "UNSC");
        assert_eq!(e.backlinks("unsc")[0].slug, "prophets");
        assert!(!e.linked("nowhere").resolved);
    }
}
