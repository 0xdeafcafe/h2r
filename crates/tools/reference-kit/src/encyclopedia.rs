//! The encyclopedia: the visual bible's articles on Halo design
//! (docs/apps/studio/visual-bible.md, "The encyclopedia"), read from
//! `content/reference/encyclopedia/<faction>/<slug>.md`.
//!
//! An article is markdown under a YAML front matter (`title`, `faction`,
//! `kind`, `summary`, `see_also`, `cards`, `sources`). `[[slug]]` and
//! `[[slug|text]]` link across factions; [`Encyclopedia`] resolves them,
//! lists what links to an article, and [`Encyclopedia::check`] reports what
//! is broken. An aesthetic article's `## Look` section holds artist rules
//! that `reference.brief` carries ([`Article::look`]).

use std::collections::BTreeMap;
use std::path::Path;

use serde::Serialize;

pub mod front;
pub mod markdown;

use front::Y;

/// The factions an article may be in, which are its folders.
pub const FACTIONS: [&str; 4] = ["forerunner", "covenant", "human", "flood"];

/// The kinds of article.
pub const KINDS: [&str; 14] = [
    "history",
    "culture",
    "species",
    "aesthetic",
    "architecture",
    "material",
    "typography",
    "company",
    "brand",
    "vehicle",
    "weapon",
    "place",
    "technology",
    "event",
];

/// A source an article cites.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Source {
    pub title: String,
    pub author: String,
    pub date: String,
    pub url: String,
}

/// One article.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Article {
    /// The name links use: the front matter's `slug`, else the file's.
    pub slug: String,
    /// Where it is, relative to the encyclopedia's directory (`human/unsc.md`).
    pub path: String,
    /// The folder it is in, which names its faction.
    pub folder: String,
    /// The file's name without `.md`.
    pub file: String,
    pub title: String,
    pub faction: String,
    pub kind: String,
    pub summary: String,
    pub see_also: Vec<String>,
    pub cards: Vec<String>,
    pub sources: Vec<Source>,
    /// Front matter keys this reader does not know.
    pub unknown_keys: Vec<String>,
    pub body: String,
}

fn text(key: &str, y: &Y) -> Result<String, String> {
    match y {
        Y::S(s) => Ok(s.clone()),
        _ => Err(format!("{key}: expected text")),
    }
}

fn strings(key: &str, y: &Y) -> Result<Vec<String>, String> {
    match y {
        Y::S(s) if s.is_empty() => Ok(Vec::new()),
        Y::S(s) => Ok(vec![s.clone()]),
        Y::L(items) => items.iter().map(|i| text(key, i)).collect(),
        Y::M(_) => Err(format!("{key}: expected a list")),
    }
}

fn sources(y: &Y) -> Result<Vec<Source>, String> {
    let items = match y {
        Y::S(s) if s.is_empty() => return Ok(Vec::new()),
        Y::S(s) => vec![Y::S(s.clone())],
        Y::L(items) => items.clone(),
        Y::M(_) => vec![y.clone()],
    };
    items
        .iter()
        .map(|i| match i {
            Y::S(s) => Ok(Source { title: s.clone(), ..Source::default() }),
            Y::M(pairs) => {
                let mut src = Source::default();
                for (k, v) in pairs {
                    let v = text(&format!("sources.{k}"), v)?;
                    match k.as_str() {
                        "title" => src.title = v,
                        "author" => src.author = v,
                        "date" => src.date = v,
                        "url" => src.url = v,
                        _ => {}
                    }
                }
                Ok(src)
            }
            Y::L(_) => Err("sources: expected title, author, date and url".to_owned()),
        })
        .collect()
}

impl Article {
    /// An article from its file's text. `path` is relative to the
    /// encyclopedia's directory (`human/unsc.md`).
    pub fn parse(path: &str, source: &str) -> Result<Article, String> {
        let (head, body) = front::split(source)?;
        let pairs = front::parse(head)?;
        let file = Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
        let folder = Path::new(path)
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_owned();
        let mut a = Article {
            slug: String::new(),
            path: path.to_owned(),
            folder,
            file,
            title: String::new(),
            faction: String::new(),
            kind: String::new(),
            summary: String::new(),
            see_also: Vec::new(),
            cards: Vec::new(),
            sources: Vec::new(),
            unknown_keys: Vec::new(),
            body: body.trim_matches('\n').to_owned(),
        };
        for (key, y) in &pairs {
            match key.as_str() {
                "title" => a.title = text(key, y)?.trim().to_owned(),
                "slug" => a.slug = text(key, y)?.trim().to_owned(),
                "faction" => a.faction = text(key, y)?.trim().to_ascii_lowercase(),
                "kind" => a.kind = text(key, y)?.trim().to_ascii_lowercase(),
                "summary" => a.summary = text(key, y)?.trim().to_owned(),
                "see_also" => a.see_also = strings(key, y)?,
                "cards" => a.cards = strings(key, y)?,
                "sources" => a.sources = sources(y)?,
                "aliases" => {}
                other => a.unknown_keys.push(other.to_owned()),
            }
        }
        if a.slug.is_empty() {
            a.slug.clone_from(&a.file);
        }
        Ok(a)
    }

    /// The slugs the body links to, once each, in order.
    pub fn body_links(&self) -> Vec<String> {
        let mut seen = Vec::new();
        for l in markdown::links(&self.body) {
            if !seen.contains(&l) {
                seen.push(l);
            }
        }
        seen
    }

    /// The body as blocks.
    pub fn blocks(&self) -> Vec<markdown::Block> {
        markdown::parse(&self.body)
    }

    /// The `## Look` section's markdown.
    pub fn look_section(&self) -> Option<String> {
        markdown::section(&self.body, "Look").filter(|s| !s.is_empty())
    }

    /// The `## Look` rules as plain lines (`- rule`), links as their text.
    pub fn look(&self) -> Vec<String> {
        self.look_section().map(|s| markdown::plain_lines(&s)).unwrap_or_default()
    }

    /// The `## Look` rules as the text a brief carries (`reference.brief`'s
    /// `articles`): the article's name, faction and kind, then each rule; or
    /// why there is none.
    pub fn look_text(&self) -> Result<String, String> {
        let rules = self.look();
        if rules.is_empty() {
            return Err(format!("{} has no ## Look section", self.slug));
        }
        Ok(format!("{} ({} {}, look):\n{}", self.name(), self.faction, self.kind, rules.join("\n")))
    }

    /// The name a row shows.
    pub fn name(&self) -> &str {
        if self.title.is_empty() { &self.slug } else { &self.title }
    }
}

/// A link of an article, with what it points at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Linked {
    pub slug: String,
    /// The article's title, or the slug when there is none.
    pub title: String,
    pub faction: Option<String>,
    pub kind: Option<String>,
    /// Whether an article has this slug.
    pub resolved: bool,
}

/// A file that does not read as an article.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Unreadable {
    pub path: String,
    pub error: String,
}

/// One finding of [`Encyclopedia::check`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub path: String,
    pub slug: String,
    pub check: &'static str,
    pub message: String,
}

/// The articles of a tree, in order: factions as [`FACTIONS`], then slug.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Encyclopedia {
    pub articles: Vec<Article>,
    pub unreadable: Vec<Unreadable>,
}

fn faction_rank(f: &str) -> usize {
    FACTIONS.iter().position(|x| *x == f).unwrap_or(FACTIONS.len())
}

impl Encyclopedia {
    /// The articles under `dir` (`<folder>/<slug>.md`, folders one deep). A
    /// directory that is not there is an empty encyclopedia.
    pub fn load(dir: &Path) -> Encyclopedia {
        let mut files: Vec<(String, Result<String, String>)> = Vec::new();
        let mut folders: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        folders.sort();
        for p in folders {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
            if p.is_dir() {
                let mut inner: Vec<_> = std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()).collect();
                inner.sort();
                for f in inner {
                    if f.extension().is_some_and(|e| e == "md") {
                        let rel = format!("{name}/{}", f.file_name().and_then(|n| n.to_str()).unwrap_or_default());
                        files.push((rel, std::fs::read_to_string(&f).map_err(|e| e.to_string())));
                    }
                }
            } else if p.extension().is_some_and(|e| e == "md") && name != "README.md" {
                files.push((name, std::fs::read_to_string(&p).map_err(|e| e.to_string())));
            }
        }
        Encyclopedia::from_files(files)
    }

    /// The articles of files given as (path, text or why it did not read).
    pub fn from_files(files: Vec<(String, Result<String, String>)>) -> Encyclopedia {
        let mut e = Encyclopedia::default();
        for (path, text) in files {
            match text.and_then(|t| Article::parse(&path, &t)) {
                Ok(a) => e.articles.push(a),
                Err(error) => e.unreadable.push(Unreadable { path, error }),
            }
        }
        e.articles.sort_by(|a, b| {
            faction_rank(&a.faction).cmp(&faction_rank(&b.faction)).then(a.faction.cmp(&b.faction)).then(a.slug.cmp(&b.slug))
        });
        e
    }

    /// The articles of (path, text) pairs; for tests.
    pub fn from_texts(files: &[(&str, &str)]) -> Encyclopedia {
        Encyclopedia::from_files(files.iter().map(|(p, t)| ((*p).to_owned(), Ok((*t).to_owned()))).collect())
    }

    /// The article with this slug (the first, when two share one).
    pub fn get(&self, slug: &str) -> Option<&Article> {
        self.articles.iter().find(|a| a.slug == slug)
    }

    /// The articles in `faction` and of `kind` that hold every word of
    /// `query` (any case) in their slug, title, summary or body.
    pub fn list(&self, faction: Option<&str>, kind: Option<&str>, query: Option<&str>) -> Vec<&Article> {
        let words: Vec<String> = query.unwrap_or_default().split_whitespace().map(str::to_ascii_lowercase).collect();
        self.articles
            .iter()
            .filter(|a| faction.is_none_or(|f| a.faction == f))
            .filter(|a| kind.is_none_or(|k| a.kind == k))
            .filter(|a| {
                if words.is_empty() {
                    return true;
                }
                let hay = format!("{} {} {} {}", a.slug, a.title, a.summary, a.body).to_ascii_lowercase();
                words.iter().all(|w| hay.contains(w))
            })
            .collect()
    }

    /// What `slug` names: the article's title, faction and kind, or the
    /// slug itself, unresolved.
    pub fn linked(&self, slug: &str) -> Linked {
        match self.get(slug) {
            Some(a) => Linked {
                slug: slug.to_owned(),
                title: a.name().to_owned(),
                faction: Some(a.faction.clone()),
                kind: Some(a.kind.clone()),
                resolved: true,
            },
            None => Linked { slug: slug.to_owned(), title: slug.to_owned(), faction: None, kind: None, resolved: false },
        }
    }

    /// What an article's body links to, resolved.
    pub fn links(&self, a: &Article) -> Vec<Linked> {
        a.body_links().iter().map(|s| self.linked(s)).collect()
    }

    /// What an article's `see_also` names, resolved.
    pub fn see_also(&self, a: &Article) -> Vec<Linked> {
        a.see_also.iter().map(|s| self.linked(s)).collect()
    }

    /// The articles that link to `slug` in their body or `see_also`, by slug.
    pub fn backlinks(&self, slug: &str) -> Vec<&Article> {
        let mut out: Vec<&Article> = self
            .articles
            .iter()
            .filter(|a| a.slug != slug)
            .filter(|a| a.see_also.iter().any(|s| s == slug) || a.body_links().iter().any(|s| s == slug))
            .collect();
        out.sort_by(|a, b| a.slug.cmp(&b.slug));
        out
    }

    /// The cards `card_exists` does not know, broken links, unknown kinds
    /// and factions, a slug that is not the file's name, duplicate slugs,
    /// a missing title or summary, unknown front matter keys, files that do
    /// not read, and an aesthetic article with no `## Look`.
    pub fn check(&self, card_exists: &dyn Fn(&str) -> bool) -> Vec<Problem> {
        let mut out = Vec::new();
        for u in &self.unreadable {
            out.push(Problem { path: u.path.clone(), slug: String::new(), check: "unreadable", message: u.error.clone() });
        }
        let mut by_slug: BTreeMap<&str, Vec<&Article>> = BTreeMap::new();
        for a in &self.articles {
            by_slug.entry(a.slug.as_str()).or_default().push(a);
        }
        for a in &self.articles {
            let mut add = |check: &'static str, message: String| {
                out.push(Problem { path: a.path.clone(), slug: a.slug.clone(), check, message });
            };
            if a.title.is_empty() {
                add("missing-title", "no title".to_owned());
            }
            if a.summary.is_empty() {
                add("missing-summary", "no one-line summary".to_owned());
            }
            if !FACTIONS.contains(&a.faction.as_str()) {
                add("unknown-faction", format!("faction {:?} is not one of {}", a.faction, FACTIONS.join(", ")));
            } else if !a.folder.is_empty() && a.folder != a.faction {
                add("faction-folder", format!("faction {} but the file is in {}/", a.faction, a.folder));
            }
            if !KINDS.contains(&a.kind.as_str()) {
                add("unknown-kind", format!("kind {:?} is not one of {}", a.kind, KINDS.join(", ")));
            }
            if a.slug != a.file {
                add("slug-file", format!("slug {:?} is not the file name {:?}", a.slug, a.file));
            }
            if by_slug.get(a.slug.as_str()).is_some_and(|v| v.len() > 1) {
                let others: Vec<&str> = by_slug[a.slug.as_str()].iter().filter(|o| o.path != a.path).map(|o| o.path.as_str()).collect();
                add("duplicate-slug", format!("slug {} is also in {}", a.slug, others.join(", ")));
            }
            for l in a.body_links() {
                if self.get(&l).is_none() {
                    add("broken-link", format!("[[{l}]] names no article"));
                }
            }
            for s in &a.see_also {
                if self.get(s).is_none() {
                    add("broken-link", format!("see_also {s} names no article"));
                }
            }
            for c in &a.cards {
                if !card_exists(c) {
                    add("unknown-card", format!("cards: no reference card {c}"));
                }
            }
            for k in &a.unknown_keys {
                add("unknown-field", format!("front matter key {k:?} is not read"));
            }
            if a.kind == "aesthetic" && a.look_section().is_none() {
                add("missing-look", "an aesthetic article has a `## Look` section of artist rules".to_owned());
            }
        }
        out
    }
}

/// The articles' directory in the checkout the binary was built from.
pub fn default_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../content/reference/encyclopedia")
}

#[cfg(test)]
mod tests;
