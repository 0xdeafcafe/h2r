//! `reference.articles`, `reference.article` and `reference.articles.check`:
//! the encyclopedia of Halo design (docs/apps/studio/visual-bible.md, "The
//! encyclopedia") over `<dir>/encyclopedia/<faction>/<slug>.md`, `dir` being
//! the cards' directory. `reference.brief` takes `articles` through
//! [`looks`].

use std::path::PathBuf;

use agent_proto::RpcError;
use reference_kit::brief::Look;
use reference_kit::encyclopedia::{Article, Encyclopedia, FACTIONS, KINDS, Linked};
use serde_json::{Value, json};
use studio_proto::method as m;

use super::default_dir;
use super::measure::invalid;
use crate::api::{MethodDef, P, Reply, def};

pub(super) const ARTICLES: MethodDef = def(
    m::REFERENCE_ARTICLES,
    "The encyclopedia's articles (content/reference/encyclopedia/<faction>/<slug>.md): short pages on Halo design (history, culture, species, aesthetic, architecture, material, typography, company, brand, vehicle, weapon, place, technology, event) that cards and briefs lean on. Filtered by `faction`, `kind` and `query` (every word, any case, in the slug, title, summary or body), in faction order (forerunner, covenant, human, flood) then slug. A file that does not read as an article is under `unreadable`. Read the articles near a subject before cutting a brief for it",
    r#"{"faction?":"forerunner|covenant|human|flood","kind?":"history|culture|species|aesthetic|architecture|material|typography|company|brand|vehicle|weapon|place|technology|event","query?":"string","dir?":"string (the cards' directory, default the checkout's content/reference; the articles are in its encyclopedia/)"}"#,
    r#"{"articles":"[{slug,title,faction,kind,summary,path}]","total":"integer","unreadable":"[{path,error}]"}"#,
    r#"{"faction":"human","dir":"$OUT/cards"}"#,
);

pub(super) const ARTICLE: MethodDef = def(
    m::REFERENCE_ARTICLE,
    "One encyclopedia article: its `front` matter (title, faction, kind, summary, see_also, cards, sources), the markdown `body`, `links` (each [[slug]] of the body, resolved: `resolved` false is a broken link), `see_also` resolved the same way, `backlinks` (the articles that link to it in their body or see_also), `cards` (each cited card id and whether it is a card) and, for an aesthetic article, `look`: the artist rules under its `## Look` heading, which `reference.brief` carries with `articles`",
    r#"{"slug":"string","dir?":"string (the cards' directory, default the checkout's content/reference)"}"#,
    r#"{"slug":"string","path":"string","front":"{title,faction,kind,summary,see_also:[string],cards:[string],sources:[{title,author,date,url}]}","body":"string","links":"[{slug,title,faction,kind,resolved}]","see_also":"[{slug,title,faction,kind,resolved}]","backlinks":"[{slug,title,faction,kind,summary}]","cards":"[{id,known}]","look":"[string]"}"#,
    r#"{"slug":"steel-plate","dir":"$OUT/cards"}"#,
);

pub(super) const CHECK: MethodDef = def(
    m::REFERENCE_ARTICLES_CHECK,
    "The checks over the encyclopedia: `broken-link` ([[slug]] or see_also naming no article), `unknown-kind`, `unknown-faction`, `faction-folder` (faction is not the folder), `slug-file` (slug is not the file name), `duplicate-slug`, `missing-title`, `missing-summary`, `unknown-card` (a cards id that is no reference card), `unknown-field` (a front matter key nothing reads), `missing-look` (an aesthetic article with no ## Look) and `unreadable`. `ok` when there are no problems",
    r#"{"dir?":"string (the cards' directory, default the checkout's content/reference)"}"#,
    r#"{"ok":"boolean","checked":"integer","problems":"[{path,slug,check,message}]"}"#,
    r#"{"dir":"$OUT/cards"}"#,
);

/// The encyclopedia under the cards' directory `dir` names (the checkout's
/// when none): an absent directory is an empty one.
fn read(p: &P) -> Result<(PathBuf, Encyclopedia), RpcError> {
    let dir = p.opt_str("dir")?.map_or_else(default_dir, PathBuf::from).join("encyclopedia");
    let enc = Encyclopedia::load(&dir);
    Ok((dir, enc))
}

fn summary(a: &Article) -> Value {
    json!({"slug": a.slug, "title": a.name(), "faction": a.faction, "kind": a.kind, "summary": a.summary, "path": a.path})
}

fn link(l: &Linked) -> Value {
    json!({"slug": l.slug, "title": l.title, "faction": l.faction, "kind": l.kind, "resolved": l.resolved})
}

pub(super) fn articles(p: &P) -> Reply {
    let (_, enc) = read(p)?;
    let faction = p.opt_str("faction")?;
    if let Some(f) = faction
        && !FACTIONS.contains(&f)
    {
        return Err(invalid(format!("faction: {}, not {f:?}", FACTIONS.join(", "))));
    }
    let kind = p.opt_str("kind")?;
    if let Some(k) = kind
        && !KINDS.contains(&k)
    {
        return Err(invalid(format!("kind: {}, not {k:?}", KINDS.join(", "))));
    }
    let rows: Vec<Value> = enc.list(faction, kind, p.opt_str("query")?).into_iter().map(summary).collect();
    Ok(json!({"articles": rows, "total": rows.len(), "unreadable": enc.unreadable}))
}

pub(super) fn article(p: &P) -> Reply {
    let (_, enc) = read(p)?;
    let slug = p.str("slug")?;
    let a = enc.get(slug).ok_or_else(|| {
        let near: Vec<&str> = enc.articles.iter().filter(|a| a.slug.contains(slug)).map(|a| a.slug.as_str()).take(8).collect();
        let hint = if near.is_empty() { "reference.articles lists them".to_owned() } else { format!("near: {}", near.join(", ")) };
        invalid(format!("slug: no article {slug:?} ({hint})"))
    })?;
    let (_, loaded) = super::cards(p)?;
    let backlinks: Vec<Value> = enc.backlinks(&a.slug).into_iter().map(summary).collect();
    let cards: Vec<Value> = a.cards.iter().map(|c| json!({"id": c, "known": loaded.card(c).is_some()})).collect();
    Ok(json!({
        "slug": a.slug,
        "path": a.path,
        "front": {
            "title": a.title,
            "faction": a.faction,
            "kind": a.kind,
            "summary": a.summary,
            "see_also": a.see_also,
            "cards": a.cards,
            "sources": a.sources,
        },
        "body": a.body,
        "links": enc.links(a).iter().map(link).collect::<Vec<_>>(),
        "see_also": enc.see_also(a).iter().map(link).collect::<Vec<_>>(),
        "backlinks": backlinks,
        "cards": cards,
        "look": a.look(),
    }))
}

pub(super) fn check(p: &P) -> Reply {
    let (_, enc) = read(p)?;
    let (_, loaded) = super::cards(p)?;
    let problems = enc.check(&|id| loaded.card(id).is_some());
    Ok(json!({"ok": problems.is_empty(), "checked": enc.articles.len(), "problems": problems}))
}

/// The `## Look` rules of the articles `reference.brief` is asked for, in
/// order: each as the text a brief carries, or why it has none.
pub(super) fn looks(dir: &std::path::Path, slugs: &[String]) -> Vec<Look> {
    let enc = Encyclopedia::load(&dir.join("encyclopedia"));
    slugs
        .iter()
        .map(|s| Look {
            slug: s.clone(),
            text: enc.get(s).map_or_else(|| Err(format!("no article {s}")), Article::look_text),
        })
        .collect()
}
