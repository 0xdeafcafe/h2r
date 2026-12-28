//! What ick has, read from its source: the pages of the window and of the
//! guide, the keys, the menus and the API's methods. Studio takes minutes to
//! build and this takes none of it, so these are the tables' own lines, and a
//! table that no longer reads this way is an error and not an empty list.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result, ensure};
use regex::Regex;

const SRC: &str = "crates/apps/studio/src";

macro_rules! re {
    ($name:ident, $text:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
    };
}

re!(TOPIC, r#"(?s)\bTopic \{\s*id: "([^"]+)",.*?\n    \},"#);
re!(STRING, r#""((?:[^"\\]|\\.)*)""#);
re!(STEP, r#"(?s)Step \{\s*name: "([^"]+)",\s*about: "([^"]*)",\s*does: "([^"]*)""#);
re!(SHELF, r#"(?m)^\s*(Editors|Keeping|Alone): ((?:"[^"]+"(?:, )?)+);"#);
re!(CONTEXT_ID, r#"Context::(\w+) => "([^"]+)""#);
re!(KEY_ROW, r#"(?:shell|panel)\((key|cmd|ctrl|shift|alt|shift_cmd|shift_alt|alt_cmd|shift_ctrl)\("([^"]+)"\), X::(\w+), (?:C::.*?, )?(?:"((?:[^"\\]|\\.)*)"|[\w:]+)\)"#);
re!(MESH_ROW, r#"\((plain|ctrl|shift|alt)\("([^"]+)"\), ToolKey::(\w+)\)"#);
re!(COMMAND, r#"(?m)^\s*def\("([^"]+)", M::(\w+), "([^"]*)", (?:None|Some\([^)]*\)), (concat!\([^)]*\([^)]*\)\)|"[^"]*"|[\w:]+), "#);
re!(SUBMENU, r#"\(Menu::(\w+), "([^"]+)"\)"#);
re!(LINK_KEY, r#"LinkPage::(\w+) => "([^"]+)""#);
re!(METHOD, r#""([a-z][a-z0-9_]*(?:\.[a-z0-9_]+)+)""#);
re!(PLANNED, r#"\bplanned\(\s*(?:m::(\w+)|"([^"]+)")"#);
re!(METHOD_CONST, r#"const ([A-Z][A-Z0-9_]*): &(?:'static )?str =\s*"([a-z][a-z0-9_]*(?:\.[a-z0-9_]+)+)""#);
re!(VARIANT, r"(?m)^    (\w+)(?:\([^)]*\))?,");

/// One row of the shortcut table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The place's id, as a page of the guide names it.
    pub place: String,
    /// `Shift+Cmd+Z`.
    pub chord: String,
    pub does: String,
}

/// Something to make, from `TOPICS` of `app/guide.rs`.
#[derive(Clone, Debug)]
pub struct Topic {
    pub name: String,
    pub lead: String,
    pub steps: Vec<String>,
    /// The page of the guide its editor has.
    pub editor: String,
    pub needs: String,
}

/// A first step, from `STEPS` of `ui/guide.rs`.
#[derive(Clone, Debug)]
pub struct Step {
    pub name: String,
    pub about: String,
    pub does: String,
}

#[derive(Debug, Default)]
pub struct Studio {
    /// The guide's pages that have a text: their shelf, and their ids in order.
    pub shelves: Vec<(String, Vec<String>)>,
    pub topics: Vec<Topic>,
    pub steps: Vec<Step>,
    /// The places keys work in, `(id, title)`, in the cheat sheet's order.
    pub places: Vec<(String, String)>,
    pub keys: Vec<Key>,
    /// Each menu item as a page writes it: `File > New > New...`.
    pub items: BTreeSet<String>,
    /// The submenus, `File > New`, and the menus.
    pub submenus: BTreeSet<String>,
    pub menus: BTreeSet<String>,
    /// The pages and documents of the window, by key.
    pub pages: BTreeSet<String>,
    pub methods: BTreeSet<String>,
}

fn text(root: &Path, path: &str) -> Result<String> {
    fs::read_to_string(root.join(path)).with_context(|| format!("reading {path}"))
}

/// The part of `text` from `from` to the first `to` after it.
fn between<'a>(text: &'a str, from: &str, to: &str, what: &str) -> Result<&'a str> {
    let at = text.find(from).with_context(|| format!("{what}: no `{from}`"))?;
    let rest = &text[at..];
    let end = rest.find(to).with_context(|| format!("{what}: no end of `{from}`"))?;
    Ok(&rest[..end])
}

fn unescape(word: &str) -> String {
    word.replace("\\\"", "\"").replace("\\u{2019}", "\u{2019}").replace("\\u{2026}", "...").replace("\\\\", "\\")
}

/// `GameContent` as `game-content`.
pub fn kebab(name: &str) -> String {
    let mut out = String::new();
    for (n, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && n > 0 {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// The value of `field: "..."` in a struct's literal.
fn field(literal: &str, field: &str) -> Option<String> {
    let at = literal.find(&format!("{field}: "))? + field.len() + 2;
    let rest = &literal[at..];
    rest.starts_with('"').then(|| STRING.captures(rest).map(|m| unescape(&m[1])))?
}

fn chord(kind: &str, key: &str) -> String {
    let mut out = String::new();
    for (word, says) in [("ctrl", "Ctrl+"), ("alt", "Alt+"), ("shift", "Shift+"), ("cmd", "Cmd+")] {
        if kind.split('_').any(|k| k == word) {
            out.push_str(says);
        }
    }
    out + key
}

/// What the keys of a mesh do (`app::mesh_tool::ToolKey`).
fn mesh_does(key: &str) -> &'static str {
    match key {
        "Vert" => "Pick points",
        "Edge" => "Pick edges",
        "Face" => "Pick faces",
        "Move" => "Move",
        "Rotate" => "Turn",
        "Scale" => "Size",
        "Extrude" => "Pull out new faces",
        "Inset" => "A smaller face inside",
        "Bevel" => "Round an edge off",
        "LoopCut" => "Cut a loop round it",
        "Delete" => "Delete",
        "Dissolve" => "Take out and close up",
        "Merge" => "Join points",
        "Fill" => "Fill a hole",
        "Duplicate" => "Duplicate",
        "Triangulate" => "Cut faces into triangles",
        "TrisToQuads" => "Join triangles into squares",
        "All" => "Pick all",
        "Deselect" => "Pick nothing",
        "Invert" => "Pick everything else",
        "Linked" => "Pick what is joined to it",
        "More" => "Pick more round it",
        "Less" => "Pick less",
        "RecalcNormals" => "Turn faces outwards",
        "Flip" => "Turn faces round",
        _ => "",
    }
}

impl Studio {
    pub fn read(root: &Path) -> Result<Self> {
        let mut out = Self::default();
        out.read_guide(root)?;
        out.read_keys(root)?;
        out.read_menus(root)?;
        out.read_pages(root)?;
        out.read_methods(root)?;
        Ok(out)
    }

    fn read_guide(&mut self, root: &Path) -> Result<()> {
        let guide = text(root, &format!("{SRC}/app/guide.rs"))?;
        let list = between(&guide, "texts! {\n", "\n}\n", "app/guide.rs")?;
        for m in SHELF.captures_iter(list) {
            self.shelves.push((m[1].to_owned(), STRING.captures_iter(&m[2]).map(|s| s[1].to_owned()).collect()));
        }
        ensure!(self.shelves.len() == 3, "app/guide.rs: the guide's pages do not read");
        for m in TOPIC.captures_iter(between(&guide, "pub static TOPICS", "\n];", "app/guide.rs")?) {
            let all = &m[0];
            let steps = between(all, "steps: [", "],", "a topic")?;
            let one = |name: &str| field(all, name).with_context(|| format!("app/guide.rs: {} has no {name}", &m[1]));
            self.topics.push(Topic {
                name: one("name")?,
                lead: one("lead")?,
                steps: STRING.captures_iter(steps).map(|s| unescape(&s[1])).collect(),
                editor: one("editor")?,
                // The one word of it that is a constant.
                needs: field(all, "needs").unwrap_or_else(|| "The game, only for the last step".to_owned()),
            });
        }
        ensure!(self.topics.len() >= 10, "app/guide.rs: what can be made does not read");
        let home = text(root, &format!("{SRC}/ui/guide.rs"))?;
        for m in STEP.captures_iter(between(&home, "const STEPS", "\n];", "ui/guide.rs")?) {
            self.steps.push(Step { name: m[1].to_owned(), about: m[2].to_owned(), does: m[3].to_owned() });
        }
        ensure!(self.steps.len() == 4, "ui/guide.rs: the first steps do not read");
        Ok(())
    }

    fn read_keys(&mut self, root: &Path) -> Result<()> {
        let table = text(root, &format!("{SRC}/app/shortcuts.rs"))?;
        let names = |from: &str| -> Result<BTreeMap<String, String>> {
            let part = between(&table, from, "\n    }\n", "app/shortcuts.rs")?;
            Ok(CONTEXT_ID.captures_iter(part).map(|m| (m[1].to_owned(), unescape(&m[2]))).collect())
        };
        let (ids, titles) = (names("fn id(self)")?, names("fn title(self)")?);
        let order = between(&table, "pub const ALL: [Context;", "];", "app/shortcuts.rs")?;
        for word in order.split("Context::").skip(1) {
            let name: String = word.chars().take_while(char::is_ascii_alphanumeric).collect();
            let (Some(id), Some(title)) = (ids.get(&name), titles.get(&name)) else { continue };
            self.places.push((id.clone(), title.clone()));
        }
        ensure!(self.places.len() >= 50 && self.places.len() == ids.len(), "app/shortcuts.rs: the places do not read");
        for m in KEY_ROW.captures_iter(&table) {
            // Its own tests bind keys too, to places that are not in `X`.
            let Some(place) = ids.get(&m[3]) else { continue };
            // The one row whose words are a constant of the colour picker.
            let does = m.get(4).map_or_else(|| "Pick up a colour from anywhere in the window".to_owned(), |w| unescape(w.as_str()));
            self.keys.push(Key { place: place.clone(), chord: chord(&m[1], &m[2]), does });
        }
        ensure!(self.keys.len() > 600, "app/shortcuts.rs: the keys do not read ({})", self.keys.len());
        let mesh = text(root, &format!("{SRC}/app/mesh_tool.rs"))?;
        let before = self.keys.len();
        for m in MESH_ROW.captures_iter(between(&mesh, "pub const KEYMAP", "\n];", "app/mesh_tool.rs")?) {
            let does = mesh_does(&m[3]);
            ensure!(!does.is_empty(), "say in studio_docs/source.rs what ToolKey::{} does", &m[3]);
            self.keys.push(Key { place: "mesh-edit".to_owned(), chord: chord(&m[1], &m[2]), does: does.to_owned() });
        }
        ensure!(self.keys.len() > before + 20, "app/mesh_tool.rs: the keys of a mesh do not read");
        Ok(())
    }

    fn read_menus(&mut self, root: &Path) -> Result<()> {
        let table = text(root, &format!("{SRC}/app/commands/catalogue.rs"))?;
        let pictures = text(root, &format!("{SRC}/ui/picture_actions.rs"))?;
        let submenus: BTreeSet<(String, String)> =
            SUBMENU.captures_iter(between(&table, "const SUBMENUS", "];", "catalogue.rs")?).map(|m| (m[1].to_owned(), m[2].to_owned())).collect();
        for m in COMMAND.captures_iter(&table) {
            let label = if let Some(plain) = m[4].strip_prefix('"') {
                unescape(plain.trim_end_matches('"'))
            } else if m[4].starts_with("concat!") {
                STRING.captures(&m[4]).map(|s| format!("{}ick", &s[1])).unwrap_or_default()
            } else {
                let name = m[4].rsplit("::").next().unwrap_or_default();
                field(&pictures.replace(" = ", ": "), &format!("const {name}: &str")).with_context(|| format!("catalogue.rs: no words for {name}"))?
            };
            let menu = if &m[2] == "Studio" { "ick" } else { &m[2] };
            let label = plain_item(&label);
            self.menus.insert(menu.to_owned());
            let (in_submenu, head) = (submenus.contains(&(m[2].to_owned(), m[3].to_owned())), format!("{menu} > {}", &m[3]));
            self.items.insert(if in_submenu { format!("{head} > {label}") } else { format!("{menu} > {label}") });
            if in_submenu {
                self.submenus.insert(head);
            }
        }
        ensure!(self.items.len() > 150, "catalogue.rs: the menus do not read ({})", self.items.len());
        Ok(())
    }

    fn read_pages(&mut self, root: &Path) -> Result<()> {
        let page = text(root, &format!("{SRC}/app/shell/page.rs"))?;
        let keys = between(&page, "pub fn key(self)", "\n    }\n", "page.rs")?;
        self.pages.extend(LINK_KEY.captures_iter(keys).map(|m| m[2].to_owned()));
        let links = self.pages.len();
        ensure!(links >= 25, "page.rs: the pages do not read");
        for list in ["pub enum Doc {", "pub enum Page {"] {
            let part = between(&page, list, "\n}\n", "page.rs")?;
            let named = VARIANT.captures_iter(part).map(|m| m[1].to_owned()).filter(|n| n != "Link" && n != "Doc");
            self.pages.extend(named.map(|n| kebab(&n)));
        }
        ensure!(self.pages.len() > links + 15, "page.rs: the documents do not read");
        Ok(())
    }

    fn read_methods(&mut self, root: &Path) -> Result<()> {
        let mut consts = BTreeMap::new();
        let mut planned = BTreeSet::new();
        let mut names = BTreeSet::new();
        // The sandboxes name their methods by a constant, in a folder of their own.
        let sandboxes = root.join(SRC).join("sandbox_library");
        let mut folders = vec![root.join(SRC).join("api"), root.join("crates/apps/studio-proto/src"), sandboxes.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).with_context(|| format!("reading {}", folder.display()))? {
                let path = entry?.path();
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                if path.is_dir() {
                    if name != "tests" {
                        folders.push(path);
                    }
                    continue;
                }
                if !name.ends_with(".rs") || name.ends_with("tests.rs") {
                    continue;
                }
                let code = fs::read_to_string(&path)?;
                names.extend(METHOD.captures_iter(&code).map(|m| m[1].to_owned()));
                consts.extend(METHOD_CONST.captures_iter(&code).map(|m| (m[1].to_owned(), m[2].to_owned())));
                if folder == sandboxes {
                    names.extend(METHOD_CONST.captures_iter(&code).map(|m| m[2].to_owned()));
                }
                planned.extend(PLANNED.captures_iter(&code).filter_map(|m| m.get(1).or(m.get(2)).map(|w| w.as_str().to_owned())));
            }
        }
        let planned: BTreeSet<&String> = planned.iter().map(|p| consts.get(p).unwrap_or(p)).collect();
        self.methods = names.iter().filter(|n| !planned.contains(n)).cloned().collect();
        ensure!(self.methods.len() > 1000, "the API's methods do not read ({})", self.methods.len());
        Ok(())
    }
}

/// A menu item's words as they are compared: with no dots at the end.
pub fn plain_item(item: &str) -> String {
    item.trim().trim_end_matches(['.', '\u{2026}']).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_reads_as_the_menus_write_it() {
        assert_eq!(chord("shift_cmd", "Z"), "Shift+Cmd+Z");
        assert_eq!(chord("key", "F5"), "F5");
        let row = r#"    over(panel(alt_cmd("Up"), X::TagData, "Previous \"section\"")),"#;
        let m = KEY_ROW.captures(row).unwrap();
        assert_eq!((chord(&m[1], &m[2]), &m[3], unescape(&m[4])), ("Alt+Cmd+Up".to_owned(), "TagData", "Previous \"section\"".to_owned()));
        let row = r#"    shell(key("G"), X::Scene, C::Take(T::Move), "Move with the pointer"),"#;
        assert_eq!(&KEY_ROW.captures(row).unwrap()[4], "Move with the pointer");
    }

    #[test]
    fn a_page_has_its_key_from_its_name() {
        assert_eq!(kebab("GameContent"), "game-content");
        assert_eq!(kebab("Map"), "map");
    }
}
