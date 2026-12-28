//! The guide's pages as Markdown for GitHub. The text is ick's own
//! (`app/guide.rs` says how it is written); its keys come after it, and the
//! pages to read next are links.

use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result, bail};

use super::source::Studio;

const FOLDER: &str = "crates/apps/studio/assets/guide";
/// The pages that are put together here, as ick puts its own together.
pub const OURS: [&str; 2] = ["start", "keys"];

/// A page of the guide as it is written.
#[derive(Debug, Default)]
pub struct Text {
    pub title: String,
    pub lead: String,
    opens: String,
    places: Vec<String>,
    next: Vec<(String, String)>,
    body: Vec<String>,
}

/// The guide's marks as Markdown's: a name between single stars is bold.
/// Stars in code are left as they are.
pub fn marks(text: &str) -> String {
    let mut out = String::new();
    for (n, part) in text.split('`').enumerate() {
        if n > 0 {
            out.push('`');
        }
        out.push_str(&if n % 2 == 0 { part.replace('*', "**") } else { part.to_owned() });
    }
    out
}

fn parse(text: &str) -> Result<Text> {
    let mut out = Text::default();
    for line in text.lines() {
        let line = line.trim();
        if let Some(title) = line.strip_prefix("# ") {
            out.title = title.to_owned();
        } else if !out.body.is_empty() || line.starts_with("## ") {
            out.body.push(line.to_owned());
        } else if let Some(opens) = line.strip_prefix("opens:") {
            out.opens = opens.trim().to_owned();
        } else if let Some(places) = line.strip_prefix("keys:") {
            out.places = places.split(',').map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect();
        } else if let Some(next) = line.strip_prefix("next:") {
            for one in next.split(';') {
                let (page, why) = one.split_once('=').context("a page to read next, and why")?;
                out.next.push((page.trim().to_owned(), why.trim().to_owned()));
            }
        } else if out.lead.is_empty() {
            out.lead = line.to_owned();
        } else if !line.is_empty() {
            bail!("a second line before the first section: {line}");
        }
    }
    Ok(out)
}

/// Every page that has a text, in the guide's order.
pub fn read(root: &Path, studio: &Studio) -> Result<Vec<(String, Text)>> {
    let mut out = Vec::new();
    for id in studio.shelves.iter().flat_map(|(_, ids)| ids) {
        let file = format!("{FOLDER}/{id}.md");
        let text = std::fs::read_to_string(root.join(&file)).with_context(|| format!("reading {file}"))?;
        out.push((id.clone(), parse(&text).with_context(|| file)?));
    }
    Ok(out)
}

fn title<'a>(texts: &'a [(String, Text)], id: &'a str) -> &'a str {
    match id {
        "start" => "Getting started",
        "keys" => "Every key",
        _ => texts.iter().find(|(known, _)| known == id).map_or(id, |(_, text)| text.title.as_str()),
    }
}

fn top(out: &mut String, name: &str, from: &str) {
    let _ = writeln!(out, "# {name}\n\n{} from {from}. Do not edit it here. -->\n\n[ick](../README.md) \u{b7} [Every feature](../README.md#every-feature)\n", super::MARK);
}

/// A line of a section. A step that names something reads as the others do.
fn line(text: &str) -> String {
    marks(text)
}

fn keys_of(out: &mut String, studio: &Studio, place: &str) -> bool {
    let mut any = false;
    let mut done: Vec<(&str, &str)> = Vec::new();
    for key in studio.keys.iter().filter(|k| k.place == place) {
        if done.contains(&(&key.chord, &key.does)) {
            continue;
        }
        if !any {
            out.push_str("| Keys | What they do |\n|---|---|\n");
        }
        any = true;
        done.push((&key.chord, &key.does));
        let _ = writeln!(out, "| `{}` | {} |", key.chord, key.does.replace('|', "\\|"));
    }
    if any {
        out.push('\n');
    }
    any
}

fn page(studio: &Studio, texts: &[(String, Text)], id: &str, text: &Text) -> String {
    let mut out = String::new();
    top(&mut out, &text.title, &format!("`{FOLDER}/{id}.md`"));
    let _ = writeln!(out, "{}\n", marks(&text.lead));
    if !text.opens.is_empty() {
        let _ = writeln!(out, "**To open it:** {}.\n", marks(&text.opens));
    }
    for said in &text.body {
        out.push_str(&line(said));
        out.push('\n');
        if said.starts_with("## ") {
            out.push('\n');
        }
    }
    // The sections part themselves from the next with a line already.
    while out.ends_with("\n\n") {
        out.pop();
    }
    out.push('\n');
    let title_of = |place: &str| studio.places.iter().find(|(id, _)| id == place).map_or(String::new(), |(_, title)| title.clone());
    // Those that work everywhere are on the page of every key.
    let places: Vec<&String> = text.places.iter().filter(|p| *p != "global").collect();
    if !places.is_empty() {
        out.push_str("## Its keys\n\n`Cmd` is `Ctrl` on Windows, Linux and in most browsers. [Every key](keys.md) has those that work everywhere.\n\n");
        for place in &places {
            if places.len() > 1 {
                let _ = writeln!(out, "**{}**\n", title_of(place));
            }
            keys_of(&mut out, studio, place);
        }
    }
    if !text.next.is_empty() {
        out.push_str("## Read next\n\n");
        for (next, why) in &text.next {
            let _ = writeln!(out, "- [{}]({next}.md): {}", title(texts, next), marks(why));
        }
    }
    out
}

fn start(studio: &Studio, texts: &[(String, Text)]) -> String {
    let mut out = String::new();
    top(&mut out, "Getting started", "`crates/apps/studio/src/ui/guide.rs` and `app/guide.rs`");
    out.push_str("Four steps take you from your disc to playing something you changed. *Home > Getting started* in ick has them with a button each, and ticks them as you go.\n\n".replace('*', "**").as_str());
    for (n, step) in studio.steps.iter().enumerate() {
        let about = if step.about.is_empty() { String::new() } else { format!(" {}", step.about) };
        let _ = writeln!(out, "{}. **{}**: {}.{about}", n + 1, step.name, step.does.trim_end_matches('.'));
    }
    out.push_str("\n## Things to make\n\nEach has a card in ick that opens the level and the editor for you. What you make goes into a package called Practice.\n\n");
    for topic in &studio.topics {
        let _ = writeln!(out, "### {}\n\n{}\n", topic.name, marks(&topic.lead));
        for (n, step) in topic.steps.iter().enumerate() {
            let _ = writeln!(out, "{}. {}", n + 1, marks(step));
        }
        let needs = if topic.needs.is_empty() { String::new() } else { format!(" Needs: {}.", lower(&topic.needs)) };
        let _ = writeln!(out, "\nIts editor: [{}]({}.md).{needs}\n", title(texts, &topic.editor), topic.editor);
    }
    out.trim_end().to_owned() + "\n"
}

fn lower(text: &str) -> String {
    let mut all = text.chars();
    all.next().map(|c| c.to_lowercase().collect::<String>() + all.as_str()).unwrap_or_default()
}

fn keys(studio: &Studio) -> String {
    let mut out = String::new();
    top(&mut out, "Every key", "`crates/apps/studio/src/app/shortcuts.rs`");
    out.push_str("`Cmd` is `Ctrl` on Windows, Linux and in most browsers. The keys of a page hide those of **Everywhere** while the page has the keyboard. **Help > Keyboard shortcuts** in ick has the same list, and changes them.\n\n");
    for (id, title) in &studio.places {
        let mut table = String::new();
        if keys_of(&mut table, studio, id) {
            let _ = write!(out, "## {title}\n\n{table}");
        }
    }
    out.trim_end().to_owned() + "\n"
}

/// Every page there is to write, by its name.
pub fn written(studio: &Studio, texts: &[(String, Text)]) -> Vec<(String, String)> {
    let mut out = vec![("start".to_owned(), start(studio, texts)), ("keys".to_owned(), keys(studio))];
    out.extend(texts.iter().map(|(id, text)| (id.clone(), page(studio, texts, id, text))));
    out
}

/// The list of the pages for the home page.
pub fn index(studio: &Studio, texts: &[(String, Text)]) -> String {
    let mut out = "| Page | What it is about |\n|---|---|\n| [Getting started](guide/start.md) | The first four steps, and ten things to make |\n| [Every key](guide/keys.md) | The keyboard, place by place |\n".to_owned();
    for (id, text) in studio.shelves.iter().flat_map(|(_, ids)| ids).filter_map(|id| texts.iter().find(|(known, _)| known == id)) {
        // Its first sentence says what is done there.
        let first = text.lead.split_once(". ").map_or(text.lead.as_str(), |(first, _)| first).trim_end_matches('.');
        let _ = writeln!(out, "| [{}](guide/{id}.md) | {} |", text.title, marks(first).replace('|', "\\|"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_bold_and_code_is_left_alone() {
        assert_eq!(marks("Press *Play* or `a*b`"), "Press **Play** or `a*b`");
    }

    #[test]
    fn a_page_reads_as_ick_reads_it() {
        let text = parse("# A\nWhat it is. More.\n\nopens: *B > C*\nkeys: scene, viewport\nnext: d = why\n\n## One\n- *E*: f\n").unwrap();
        assert_eq!((text.title.as_str(), text.lead.as_str(), text.opens.as_str()), ("A", "What it is. More.", "*B > C*"));
        assert_eq!((text.places.len(), text.next.len(), text.body.len()), (2, 1, 2));
        assert!(parse("# A\nOne.\nTwo.\n").is_err());
    }
}
