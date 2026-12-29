//! What is on screen that can be pointed at, by ids a person could read:
//! `tools-world/scatter`, the window's name and the control's.

use serde::Serialize;

/// A control the last frame drew.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Control {
    pub id: String,
    pub name: String,
    /// What its tooltip says it does.
    pub does: String,
    /// The window it is in.
    #[serde(rename = "in")]
    pub window: String,
    /// `[left, top, right, bottom]` in points.
    pub rect: [f32; 4],
    /// Scrolled out of sight.
    pub hidden: bool,
    /// Why it is off.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub off: String,
    /// Dear ImGui's id.
    #[serde(skip)]
    pub key: u32,
}

fn slug(words: &str) -> String {
    let mut out = String::new();
    for c in words.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// The window's own part of its name: Dear ImGui writes a child as
/// `Parent/child_1A2B3C4D`.
pub fn window(name: &str) -> &str {
    let last = name.rsplit('/').find(|part| !part.is_empty()).unwrap_or(name);
    let last = last.rsplit_once('_').filter(|(_, hash)| hash.len() == 8 && hash.bytes().all(|b| b.is_ascii_hexdigit())).map_or(last, |(name, _)| name);
    last.rsplit("##").next().unwrap_or(last).trim_start_matches('#')
}

/// Give each its id: one of a name already taken gets a number, in the order
/// they are drawn.
pub fn name_all(controls: &mut Vec<Control>) {
    controls.retain(|c| !slug(&c.name).is_empty());
    let mut seen = std::collections::HashMap::<String, usize>::new();
    let mut taken = std::collections::HashSet::new();
    for c in controls {
        c.window = window(&c.window).to_owned();
        let name = format!("{}/{}", slug(&c.window), slug(&c.name));
        let n = seen.entry(name.clone()).or_default();
        c.id = loop {
            *n += 1;
            let id = if *n == 1 { name.clone() } else { format!("{name}-{n}") };
            // The second `1` is `1-2`, and so is a `1/2` after it.
            if taken.insert(id.clone()) {
                break id;
            }
        };
    }
}

/// The control `asked` names: its id, else its name where only one in sight
/// has it. None is not a guess: [`nearest`] says what is close.
pub fn find<'a>(controls: &'a [Control], asked: &str) -> Option<&'a Control> {
    if let Some(c) = controls.iter().find(|c| c.id == asked) {
        return Some(c);
    }
    let mut named = controls.iter().filter(|c| c.name.eq_ignore_ascii_case(asked)).collect::<Vec<_>>();
    if named.iter().any(|c| !c.hidden) {
        named.retain(|c| !c.hidden);
    }
    match named[..] {
        [one] => Some(one),
        _ => None,
    }
}

/// For his own walks, which name a control as the page writes it: the first
/// of that name, one in sight before one that is not.
pub fn first<'a>(controls: &'a [Control], name: &str) -> Option<&'a Control> {
    let same = |c: &&Control| c.id == name || c.name.eq_ignore_ascii_case(name);
    controls.iter().filter(|c| !c.hidden).find(same).or_else(|| controls.iter().find(same))
}

fn apart(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let swap = corner + usize::from(x != *y);
            corner = row[j + 1];
            row[j + 1] = swap.min(corner + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// The ids closest to `asked`, the closest first.
pub fn nearest(controls: &[Control], asked: &str, n: usize) -> Vec<String> {
    let asked = slug(asked.rsplit('/').next().unwrap_or(asked));
    let mut near: Vec<_> = controls.iter().map(|c| {
        let name = slug(&c.name);
        let part = !asked.is_empty() && (name.contains(&asked) || asked.contains(&name));
        (if part { 0 } else { apart(&asked, &name) }, &c.id)
    }).collect();
    near.sort();
    near.into_iter().take(n).map(|(_, id)| id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen() -> Vec<Control> {
        let one = |name: &str, window: &str, hidden| Control { name: name.into(), window: window.into(), hidden, ..Control::default() };
        let mut all = vec![
            one("Scatter", "##tools-world", false), one("Place", "World/##strip_0A1B2C3D", false), one("Search", "Library", false),
            one("Search", "Level", false), one("Search", "Level", false), one("Wear it down", "Ground", true), one("", "Level", false),
        ];
        name_all(&mut all);
        all
    }

    #[test]
    fn ids_are_words_and_each_its_own() {
        let ids: Vec<_> = seen().into_iter().map(|c| c.id).collect();
        assert_eq!(ids, ["tools-world/scatter", "strip/place", "library/search", "level/search", "level/search-2", "ground/wear-it-down"]);
    }

    /// Would fail if `1/2` after two of the name `1` got the second one's id,
    /// and a press on either went to the first.
    #[test]
    fn a_name_that_reads_as_anothers_number_has_an_id_of_its_own() {
        let one = |name: &str| Control { name: name.into(), window: "Speed".into(), ..Control::default() };
        let mut all = vec![one("1"), one("1"), one("1/2"), one("1")];
        name_all(&mut all);
        let ids: Vec<_> = all.into_iter().map(|c| c.id).collect();
        assert_eq!(ids, ["speed/1", "speed/1-2", "speed/1-2-2", "speed/1-3"]);
    }

    #[test]
    fn a_name_two_have_is_not_guessed_at() {
        let all = seen();
        assert_eq!(find(&all, "scatter").unwrap().id, "tools-world/scatter");
        assert_eq!(find(&all, "level/search-2").unwrap().id, "level/search-2");
        assert_eq!(find(&all, "Search"), None);
        assert_eq!(find(&all, "tools-world/scater"), None);
        assert_eq!(nearest(&all, "tools-world/scater", 1), ["tools-world/scatter"]);
        assert_eq!(nearest(&all, "wear", 1), ["ground/wear-it-down"]);
        assert_eq!(first(&all, "Search").unwrap().id, "library/search");
    }
}
