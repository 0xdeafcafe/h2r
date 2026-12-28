//! The pieces of a HUD's file changed, put in, taken away and put in
//! another order (docs/tools/hud-kit/hud-kit.md, "HUDs as data"). The file is cut at its
//! pieces and joined again, so every piece keeps its own lines and the
//! comment over it, and the rest of the file stays letter for letter.
//!
//! What is made is read as a HUD before it is returned: a piece the HUD
//! refuses is an error, and the caller's text is as it was.

use std::collections::{BTreeMap, BTreeSet};

use crate::data;
use crate::model::Hud;

/// How far in the pieces are when a file has none to go by.
const INDENT: usize = 2;
const HEAD: &str = "name: cut\nelements:\n";

/// A file cut at its pieces.
struct Cut {
    /// Every line up to and with `elements:`.
    head: Vec<String>,
    /// Each piece's lines, from the comment over it, as if it were at the
    /// left edge.
    pieces: Vec<String>,
    /// What follows the last piece.
    tail: Vec<String>,
    indent: usize,
}

fn read(yaml: &str) -> Result<Hud, String> {
    data::parse(yaml).map_err(|e| e.to_string())
}

fn indent_of(line: &str) -> usize {
    line.len() - line.trim_start_matches(' ').len()
}

fn is_comment(line: &str) -> bool {
    line.trim_start().starts_with('#')
}

fn starts_piece(line: &str, indent: usize) -> bool {
    indent_of(line) == indent && line[indent..].strip_prefix('-').is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

/// `text` with every line `by` further in.
fn moved_in(text: &str, by: usize) -> String {
    let pad = " ".repeat(by);
    text.lines().map(|l| if l.is_empty() { "\n".to_owned() } else { format!("{pad}{l}\n") }).collect()
}

impl Cut {
    /// The lines of `yaml`, cut. `None` when its pieces are not written as
    /// a list of their own lines.
    fn lines(yaml: &str) -> Option<Self> {
        let lines: Vec<&str> = yaml.lines().collect();
        let at = lines.iter().position(|l| l.starts_with("elements:"))?;
        let rest = lines[at]["elements:".len()..].split(" #").next().unwrap_or("").trim();
        let own = |l: &[&str]| l.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>();
        if rest == "[]" {
            let mut head = own(&lines[..at]);
            head.push(lines[at].replacen("[]", "", 1).trim_end().to_owned());
            return Some(Self { head, pieces: Vec::new(), tail: own(&lines[at + 1..]), indent: INDENT });
        }
        let body = at + 1;
        let first = (body..lines.len()).find(|n| !lines[*n].trim().is_empty() && !is_comment(lines[*n]))?;
        let indent = indent_of(lines[first]);
        if !rest.is_empty() || !starts_piece(lines[first], indent) {
            return None;
        }
        let ends = |l: &str| !l.trim().is_empty() && !is_comment(l) && indent_of(l) <= indent && !starts_piece(l, indent);
        let mut end = (first..lines.len()).find(|n| ends(lines[*n])).unwrap_or(lines.len());
        // A comment after the last piece is about the file, not the piece.
        while end > first && (lines[end - 1].trim().is_empty() || (is_comment(lines[end - 1]) && indent_of(lines[end - 1]) <= indent)) {
            end -= 1;
        }
        let over = |mut from: usize| {
            while from > body && is_comment(lines[from - 1]) && indent_of(lines[from - 1]) == indent {
                from -= 1;
            }
            from
        };
        let starts: Vec<usize> = (first..end).filter(|n| starts_piece(lines[*n], indent)).map(over).collect();
        let to = starts.iter().skip(1).copied().chain([end]);
        let left = |l: &str| if indent_of(l) < indent { l.trim_start().to_owned() } else { l[indent..].to_owned() };
        let piece = |(from, to): (&usize, usize)| lines[*from..to].iter().map(|l| left(l) + "\n").collect();
        let pieces = starts.iter().zip(to).map(piece).collect();
        Some(Self { head: own(&lines[..starts[0]]), pieces, tail: own(&lines[end..]), indent })
    }

    /// `yaml` cut, and the HUD it is. A file whose pieces are written on
    /// one line is written out first.
    fn of(yaml: &str) -> Result<(Self, Hud), String> {
        let hud = read(yaml)?;
        let whole = |cut: &Self| cut.pieces.len() == hud.elements.len();
        if let Some(cut) = Self::lines(yaml).filter(whole) {
            return Ok((cut, hud));
        }
        let written = match hud.elements.first() {
            Some(e) => data::edit(yaml, e.id, "id", &quoted(e.id)).map_err(|e| e.to_string())?,
            None => return Err("its list of pieces could not be found".into()),
        };
        let cut = Self::lines(&written).filter(whole).ok_or("its list of pieces could not be told apart")?;
        Ok((cut, hud))
    }

    fn join(&self) -> Result<String, String> {
        let mut out = String::new();
        let line = |out: &mut String, l: &str| {
            out.push_str(l);
            out.push('\n');
        };
        for l in &self.head {
            let none = self.pieces.is_empty() && l.starts_with("elements:");
            line(&mut out, &if none { l.replacen("elements:", "elements: []", 1) } else { l.clone() });
        }
        for piece in &self.pieces {
            out.push_str(&moved_in(piece, self.indent));
        }
        for l in &self.tail {
            line(&mut out, l);
        }
        read(&out)?;
        Ok(out)
    }
}

/// `text` as a value of the file.
pub fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

fn alone(piece: &str) -> String {
    format!("{HEAD}{}", moved_in(piece, INDENT))
}

/// The one piece `piece` is.
fn only(piece: &str) -> Result<Hud, String> {
    let hud = read(&alone(piece))?;
    if hud.elements.len() == 1 { Ok(hud) } else { Err("it is not one piece".into()) }
}

/// `piece` with its field `key` of its own (`id`, `over`) made `to`.
fn with(piece: &str, key: &str, to: &str) -> Result<String, String> {
    let id = only(piece)?.elements[0].id;
    let reads = |text: &str| {
        only(text).is_ok_and(|hud| if key == "id" { hud.elements[0].id == to } else { hud.elements[0].over == Some(to) })
    };
    let mut done = false;
    let lines = piece.lines().map(|l| {
        let own = l.strip_prefix("- ").or_else(|| l.strip_prefix("  ")).filter(|l| l.strip_prefix(key).is_some_and(|l| l.starts_with(':')));
        if own.is_none() || done {
            return format!("{l}\n");
        }
        done = true;
        let plain = to.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')) && to.starts_with(|c: char| c.is_ascii_alphabetic());
        format!("{}{key}: {}\n", &l[..2], if plain { to.to_owned() } else { quoted(to) })
    });
    let made: String = lines.collect();
    if done && reads(&made) {
        return Ok(made);
    }
    let written = data::edit(&alone(piece), id, key, &quoted(to)).map_err(|e| e.to_string())?;
    let cut = Cut::lines(&written).and_then(|c| c.pieces.into_iter().next());
    cut.filter(|text| reads(text)).ok_or_else(|| format!("{id} could not be named {to}"))
}

/// A name like `id` that is not in `taken`.
fn fresh(id: &str, taken: &BTreeSet<String>) -> String {
    if !taken.contains(id) {
        return id.to_owned();
    }
    let stem = match id.rsplit_once('-') {
        Some((stem, n)) if !stem.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => stem,
        _ => id,
    };
    (2..).map(|n| format!("{stem}-{n}")).find(|id| !taken.contains(id)).expect("there is always another number")
}

/// Where the pieces `ids` are, in the order of the file.
fn places(hud: &Hud, ids: &[String]) -> Result<Vec<usize>, String> {
    if let Some(id) = ids.iter().find(|id| hud.element(id).is_none()) {
        return Err(format!("{id} is not a piece of {}", hud.name));
    }
    Ok((0..hud.elements.len()).filter(|n| ids.iter().any(|id| id == hud.elements[*n].id)).collect())
}

/// `yaml` with the field `field` of piece `id` made `value`, as
/// [`data::edit`] does. That piece is written out again under the comment it
/// has, and no other is touched.
pub fn set(yaml: &str, id: &str, field: &str, value: &str) -> Result<String, String> {
    let (mut cut, hud) = Cut::of(yaml)?;
    let at = places(&hud, &[id.to_owned()])?[0];
    let was = &cut.pieces[at];
    let written = data::edit(&alone(was), id, field, value).map_err(|e| e.to_string())?;
    let made = Cut::lines(&written).and_then(|c| c.pieces.into_iter().next()).ok_or("its lines could not be told apart")?;
    let over: String = was.lines().take_while(|l| is_comment(l)).map(|l| format!("{l}\n")).collect();
    let gap = was.lines().rev().take_while(|l| l.is_empty()).count();
    cut.pieces[at] = over + &made + &"\n".repeat(gap);
    cut.join()
}

/// `yaml` with piece `id` written as `text`, under the comment it has.
pub(crate) fn rewrite(yaml: &str, id: &str, text: &str) -> Result<String, String> {
    let (mut cut, hud) = Cut::of(yaml)?;
    let at = places(&hud, &[id.to_owned()])?[0];
    let was = &cut.pieces[at];
    let over: String = was.lines().take_while(|l| is_comment(l)).map(|l| format!("{l}\n")).collect();
    let gap = was.lines().rev().take_while(|l| l.is_empty()).count();
    cut.pieces[at] = over + text + &"\n".repeat(gap);
    cut.join()
}

/// The lines of the pieces `ids`, for [`put`] to put in this HUD or another.
pub fn take(yaml: &str, ids: &[String]) -> Result<Vec<String>, String> {
    let (cut, hud) = Cut::of(yaml)?;
    Ok(places(&hud, ids)?.into_iter().map(|n| cut.pieces[n].clone()).collect())
}

/// `yaml` with `pieces` before its piece number `at` (past the last, after
/// it), and the names they have there. A name that is taken gets a number,
/// and a piece drawn on another that comes with it stays on that one.
pub fn put(yaml: &str, at: usize, pieces: &[String]) -> Result<(String, Vec<String>), String> {
    let (mut cut, hud) = Cut::of(yaml)?;
    let mut taken: BTreeSet<String> = hud.elements.iter().map(|e| e.id.to_owned()).collect();
    let (mut names, mut made, mut over) = (BTreeMap::new(), Vec::new(), Vec::new());
    for piece in pieces {
        let e = only(piece)?.elements.remove(0);
        let id = fresh(e.id, &taken);
        taken.insert(id.clone());
        made.push(if id == e.id { piece.clone() } else { with(piece, "id", &id)? });
        names.insert(e.id, id);
        over.push(e.over);
    }
    for (piece, over) in made.iter_mut().zip(&over) {
        if let Some(to) = over.and_then(|over| names.get(over)).filter(|to| Some(to.as_str()) != *over) {
            *piece = with(piece, "over", to)?;
        }
    }
    let ids = made.iter().map(|p| Ok(only(p)?.elements[0].id.to_owned())).collect::<Result<_, String>>()?;
    let at = at.min(cut.pieces.len());
    cut.pieces.splice(at..at, made);
    Ok((cut.join()?, ids))
}

/// `yaml` without the pieces `ids`.
pub fn remove(yaml: &str, ids: &[String]) -> Result<String, String> {
    let (mut cut, hud) = Cut::of(yaml)?;
    let gone = places(&hud, ids)?;
    let mut n = 0;
    cut.pieces.retain(|_| {
        n += 1;
        !gone.contains(&(n - 1))
    });
    cut.join()
}

/// `yaml` with its pieces in another order: `order` has the number each one
/// has in `yaml`, once.
pub fn reorder(yaml: &str, order: &[usize]) -> Result<String, String> {
    let (mut cut, _) = Cut::of(yaml)?;
    let mut all = order.to_vec();
    all.sort_unstable();
    if !all.iter().copied().eq(0..cut.pieces.len()) {
        return Err("the order does not have every piece once".into());
    }
    cut.pieces = order.iter().map(|n| cut.pieces[*n].clone()).collect();
    cut.join()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
# The top.
name: tried
elements:
  # Over the first.
  - id: a.bar
    kind: meter
    art: {type: strip-meter}
    at: {anchor: top-left, full: [1, 2]}

  # Over the second,
  # on two lines.
  - id: a.words
    kind: text
    over: a.bar
    longest: \"- id: not a piece\"
    at: {anchor: top-left, full: [3, 4]} # its place
  - {id: a.done, kind: banner, longest: DONE}
# The foot.
";

    fn ids(yaml: &str) -> Vec<&'static str> {
        read(yaml).unwrap().elements.iter().map(|e| e.id).collect()
    }

    fn own(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn a_file_is_joined_as_it_was_cut() {
        for (name, yaml) in data::BUILTIN.into_iter().chain([("tried", FILE)]) {
            let (cut, hud) = Cut::of(yaml).unwrap();
            assert_eq!(cut.pieces.len(), hud.elements.len(), "{name}");
            assert_eq!(cut.join().unwrap(), yaml, "{name}");
        }
    }

    #[test]
    fn a_copy_gets_a_name_of_its_own_and_stays_on_its_own() {
        let both = take(FILE, &own(&["a.words", "a.bar"])).unwrap();
        assert!(both[1].starts_with("# Over the second,\n# on two lines.\n- id: a.words\n"), "{}", both[1]);
        let (made, names) = put(FILE, 1, &both).unwrap();
        assert_eq!(names, ["a.bar-2", "a.words-2"]);
        assert_eq!(ids(&made), ["a.bar", "a.bar-2", "a.words-2", "a.words", "a.done"]);
        let hud = read(&made).unwrap();
        assert_eq!(hud.element("a.words-2").unwrap().over, Some("a.bar-2"));
        assert_eq!(hud.element("a.words").unwrap().over, Some("a.bar"));
        assert!(made.starts_with("# The top.") && made.ends_with("# The foot.\n"), "{made}");
        // The next copy goes on counting, one written on a line too.
        let (made, names) = put(&made, 99, &take(&made, &own(&["a.bar-2", "a.done"])).unwrap()).unwrap();
        assert_eq!(names, ["a.bar-3", "a.done-2"]);
        assert_eq!(ids(&made).last(), Some(&"a.done-2"));
    }

    #[test]
    fn a_piece_goes_with_the_comment_over_it() {
        let made = remove(FILE, &own(&["a.words"])).unwrap();
        assert_eq!(ids(&made), ["a.bar", "a.done"]);
        assert!(!made.contains("Over the second") && made.contains("Over the first") && made.contains("The foot"), "{made}");
        assert!(remove(FILE, &own(&["a.none"])).is_err());
    }

    #[test]
    fn a_field_is_set_and_the_other_pieces_stay_as_they_are() {
        let made = set(FILE, "a.bar", "at.full", "[9, 9]").unwrap();
        assert_eq!(read(&made).unwrap().element("a.bar").unwrap().at.full, (9, 9));
        let from = |text: &str| text[text.find("  # Over the second").unwrap()..].to_owned();
        assert!(made.starts_with("# The top.\nname: tried\nelements:\n  # Over the first.\n  - id: a.bar\n"), "{made}");
        assert_eq!(from(&made), from(FILE));
        assert!(set(FILE, "a.bar", "at.full", "4").is_err() && set(FILE, "a.none", "at.full", "[9, 9]").is_err());
    }

    #[test]
    fn a_hud_with_no_pieces_takes_one_again() {
        let none = remove(FILE, &own(&["a.bar", "a.words", "a.done"])).unwrap();
        assert!(ids(&none).is_empty() && none.contains("elements: []\n"), "{none}");
        let (made, _) = put(&none, 0, &take(FILE, &own(&["a.done"])).unwrap()).unwrap();
        assert_eq!(ids(&made), ["a.done"]);
    }

    #[test]
    fn pieces_go_in_another_order_with_their_lines() {
        let made = reorder(FILE, &[2, 0, 1]).unwrap();
        assert_eq!(ids(&made), ["a.done", "a.bar", "a.words"]);
        assert!(made.contains("  # Over the first.\n  - id: a.bar\n"), "{made}");
        assert_eq!(reorder(&made, &[1, 2, 0]).unwrap(), FILE);
        for wrong in [&[0, 1][..], &[0, 1, 1], &[0, 1, 3]] {
            assert!(reorder(FILE, wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn a_list_on_one_line_is_written_out() {
        let line = "name: tried\nelements: [{id: a, kind: banner, longest: A}, {id: b, kind: banner, longest: B}]\n";
        assert_eq!(ids(&reorder(line, &[1, 0]).unwrap()), ["b", "a"]);
        let (made, names) = put(line, 1, &take(line, &own(&["a"])).unwrap()).unwrap();
        assert_eq!((ids(&made), names), (vec!["a", "a-2", "b"], own(&["a-2"])));
    }

    #[test]
    fn what_is_not_a_piece_is_refused() {
        for wrong in ["", "- id: x\n", "- id: x\n  kind: text\n", "- id: x\n  kind: banner\n  longest: X\n- id: y\n  kind: banner\n  longest: Y\n"] {
            assert!(put(FILE, 0, &[wrong.to_owned()]).is_err(), "{wrong:?}");
        }
    }
}
