//! Every feature a person can use, and the home page's table of them.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

use super::guide::{self, Text};
use super::source::{Studio, plain_item};

pub const FILE: &str = "crates/apps/studio/assets/guide/features.toml";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    #[serde(rename = "editor")]
    pub editors: Vec<Editor>,
}

/// An editor, or a part of the window, and what it does.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Editor {
    pub name: String,
    /// Its page of the guide.
    pub guide: Option<String>,
    /// The places its keys work in, by id. Those that work everywhere are
    /// everybody's.
    #[serde(default)]
    pub places: Vec<String>,
    pub features: Vec<Feature>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feature {
    pub name: String,
    /// What it is, in one line.
    pub is: String,
    /// Where it is in ick. `*File > Save*` is a menu item, and has to be one.
    pub at: String,
    /// Its keys, `Cmd+S, F5`.
    #[serde(default)]
    pub keys: String,
    /// In ick for a computer: `yes`, which needs no saying.
    #[serde(default = "yes")]
    pub desktop: String,
    /// In the browser: `yes`, `no`, or what of it is there.
    pub browser: String,
    /// The methods an agent does it with, `tag.get, tag.set`.
    #[serde(default)]
    pub api: String,
    /// The page of the window it is, by its key.
    #[serde(default)]
    pub page: String,
}

fn yes() -> String {
    "yes".to_owned()
}

fn listed(words: &str) -> impl Iterator<Item = &str> {
    words.split(", ").map(str::trim).filter(|w| !w.is_empty())
}

pub fn read(root: &Path) -> Result<List> {
    let text = std::fs::read_to_string(root.join(FILE)).with_context(|| format!("reading {FILE}"))?;
    toml::from_str(&text).with_context(|| format!("reading {FILE}"))
}

/// The words between single stars.
fn starred(text: &str) -> impl Iterator<Item = &str> {
    text.split('*').skip(1).step_by(2)
}

/// The keys of a feature as the shortcut table has them. The comma that stands
/// between keys is written `Comma` when it is one.
fn keys(words: &str) -> impl Iterator<Item = &str> {
    listed(words).map(|k| if k == "Comma" { "," } else { k })
}

/// What the list says that is not so, and what it leaves out.
pub fn wrong(list: &List, studio: &Studio) -> Vec<String> {
    let mut out = Vec::new();
    let (mut names, mut pages, mut places, mut items) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    let guides: BTreeSet<&str> = studio.shelves.iter().flat_map(|(_, ids)| ids.iter().map(String::as_str)).collect();
    for editor in &list.editors {
        if let Some(page) = editor.guide.as_deref().filter(|g| !guides.contains(g) && !guide::OURS.contains(g)) {
            out.push(format!("{}: the guide has no page {page}", editor.name));
        }
        for place in &editor.places {
            if !studio.places.iter().any(|(id, _)| id == place) {
                out.push(format!("{}: no keys work in a place called {place}", editor.name));
            }
            places.insert(place.as_str());
        }
        for f in &editor.features {
            let mut bad = |what: String| out.push(format!("{} > {}: {what}", editor.name, f.name));
            if !names.insert((&editor.name, &f.name)) {
                bad("is there twice".to_owned());
            }
            if f.is.is_empty() || f.at.is_empty() || f.browser.is_empty() {
                bad("has to say what it is, where it is and whether the browser has it".to_owned());
            }
            for key in keys(&f.keys) {
                let there = studio.keys.iter().any(|k| k.chord == key && (k.place == "global" || editor.places.contains(&k.place)));
                if !there {
                    bad(format!("no key {key} here"));
                }
            }
            for way in starred(&f.at) {
                let Some((menu, _)) = way.split_once(" > ") else { continue };
                if !studio.menus.contains(menu) {
                    continue;
                }
                let way = plain_item(way);
                if !studio.items.contains(&way) && !studio.submenus.contains(&way) {
                    bad(format!("no menu item {way}"));
                }
                items.insert(way);
            }
            for method in listed(&f.api) {
                if !studio.methods.contains(method) {
                    bad(format!("no method {method}"));
                }
            }
            for page in listed(&f.page) {
                if !studio.pages.contains(page) {
                    bad(format!("no page {page}"));
                }
                pages.insert(page);
            }
        }
    }
    out.extend(studio.pages.iter().filter(|p| !pages.contains(p.as_str())).map(|p| format!("the page {p} has no feature")));
    out.extend(studio.places.iter().filter(|(id, _)| !places.contains(id.as_str())).map(|(id, _)| format!("the keys of {id} belong to no editor")));
    out.extend(studio.items.iter().filter(|i| !items.contains(*i)).map(|i| format!("the menu item {i} has no feature")));
    out
}

fn cell(text: &str) -> String {
    guide::marks(text).replace('|', "\\|")
}

/// Each of `words` in code.
fn coded<'a>(words: impl Iterator<Item = &'a str>) -> String {
    words.map(|w| format!("`{}`", w.replace('|', "\\|"))).collect::<Vec<_>>().join(", ")
}

/// Yes and no as words, with what is said after them; anything else is what
/// of it is there.
fn has(word: &str) -> String {
    let said = |start: &str| word.strip_prefix(start).filter(|rest| rest.is_empty() || rest.starts_with([',', '.']));
    if let Some(rest) = said("yes") {
        return format!("Yes{}", cell(rest));
    }
    if let Some(rest) = said("no") {
        return format!("No{}", cell(rest));
    }
    format!("In part: {}", cell(word))
}

fn table(list: &List) -> String {
    let mut out = "| Feature | What it is | Where in ick | Keys | Desktop | Browser | Agents |\n|---|---|---|---|---|---|---|\n".to_owned();
    for editor in &list.editors {
        let more = editor.guide.as_deref().map(|page| format!(" ([guide](guide/{page}.md))")).unwrap_or_default();
        let _ = writeln!(out, "| **{}**{more} | | | | | | |", editor.name);
        for f in &editor.features {
            let cells = [cell(&f.name), cell(&f.is), cell(&f.at), coded(keys(&f.keys)), has(&f.desktop), has(&f.browser), coded(listed(&f.api))];
            let _ = writeln!(out, "| {} |", cells.join(" | "));
        }
    }
    out
}

/// The home page.
pub fn home(list: &List, studio: &Studio, texts: &[(String, Text)]) -> String {
    let count: usize = list.editors.iter().map(|e| e.features.len()).sum();
    let head = include_str!("home.md");
    let editors = list.editors.iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(" \u{b7} ");
    head.replace("{mark}", super::MARK)
        .replace("{count}", &count.to_string())
        .replace("{editors}", &editors)
        .replace("{table}", table(list).trim_end())
        .replace("{guide}", guide::index(studio, texts).trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_in_a_cell_does_not_end_it() {
        assert_eq!(cell("*Find* a | or b"), "**Find** a \\| or b");
        assert_eq!(coded(keys("Cmd+S, Comma")), "`Cmd+S`, `,`");
        assert_eq!(coded(keys("")), "");
    }

    #[test]
    fn a_feature_that_names_what_is_not_there_is_wrong() {
        let list: List = toml::from_str(
            r#"[[editor]]
            name = "A"
            places = ["nowhere"]
            features = [{ name = "B", is = "c", at = "*File > Nothing*", keys = "Q", browser = "yes", api = "no.method", page = "gone" }]"#,
        )
        .unwrap();
        let studio = Studio { menus: ["File".to_owned()].into(), ..Studio::default() };
        assert_eq!(wrong(&list, &studio).len(), 5);
    }
}
