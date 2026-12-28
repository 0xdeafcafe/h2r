//! What a level's author changed of the map's own scripts, in the level
//! document: the source of each definition that is not the map's.
//!
//! ```toml
//! [[scripts.define]]
//! kind = "script"
//! name = "opening"
//! was = "0f1e2d3c4b5a6978"      # the map's own source of it, hashed
//! kept = 2                      # the lines that are the map's own still
//! source = """
//! (script startup opening
//!   (sleep 30))
//! """
//!
//! [[scripts.call]]              # one the map's own scripts do not show
//! index = 300
//! name = "invented_pair"
//! returns = "void"
//! takes = ["short", "short"]
//! ```
//!
//! A definition with no `was` is new. A document with lines of the map's own
//! scripts in it is the disc's in part, and is marked so
//! ([`ScriptsDoc::of_the_disc`]). The build compiles the source into the
//! map's tables (`workspace::level_scripts`), so a document that does not
//! compile builds nothing. The build has no executable, whose table says how
//! each function is called, so the document says it of those the map's own
//! scripts do not call the same way.
use super::*;

/// [`DefineDoc::kind`]s.
pub const SCRIPT: &str = "script";
pub const GLOBAL: &str = "global";

/// The scripts of a level that are not the map's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptsDoc {
    /// The definitions, in the order the level's tables have them.
    #[serde(default, rename = "define", skip_serializing_if = "Vec::is_empty")]
    pub defines: Vec<DefineDoc>,
    /// How the functions they call are called.
    #[serde(default, rename = "call", skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<CallDoc>,
}

/// One script or global.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefineDoc {
    /// [`SCRIPT`] or [`GLOBAL`].
    pub kind: String,
    pub name: String,
    /// [`source_hash`] of the map's own; none for one the map does not have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    /// What the map calls it, for one the level gave another name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// How many lines of the map's own scripts are in it ([`kept_lines`]).
    #[serde(default, skip_serializing_if = "is_none")]
    pub kept: u32,
    pub source: String,
}

fn is_none(lines: &u32) -> bool {
    *lines == 0
}

/// How one of the game's script functions is called.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallDoc {
    /// Its number in the executable's table.
    pub index: u16,
    pub name: String,
    /// The type it gives.
    pub returns: String,
    /// The types it takes; none for one that reads its own arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takes: Option<Vec<String>>,
}

/// What a definition's source is known by.
pub fn source_hash(source: &str) -> String {
    short_hash(source.as_bytes())
}

/// How many of the map's own lines in a row a new definition has before they
/// are taken for a copy: one call alone may be what any author writes.
const COPIED: usize = 2;

/// The lines of a definition that say something, as `hs` writes them: a call
/// with what it is given, up to where it ends. The first names the
/// definition, and a word alone is `(begin` or a call that is given nothing.
fn lines(source: &str) -> Vec<&str> {
    let said = source.lines().skip(1).filter_map(|l| l.trim().split(')').next());
    said.filter(|l| l.split_whitespace().nth(1).is_some()).collect()
}

/// The most lines in a row that `a` and `b` both have.
fn in_a_row(a: &[&str], b: &[&str]) -> usize {
    let mut most = 0;
    // The run that ends at each line of `b`, for the line of `a` before.
    let mut runs = vec![0; b.len() + 1];
    for line in a {
        for i in (0..b.len()).rev() {
            runs[i + 1] = if b[i] == *line { runs[i] + 1 } else { 0 };
            most = most.max(runs[i + 1]);
        }
    }
    most
}

/// How many lines of the map's own definitions `own` are in `source`: any of
/// `was`, the one it is a change of, or [`COPIED`] and more of another.
pub fn kept_lines(source: &str, was: Option<&str>, own: &[&str]) -> u32 {
    let now = lines(source);
    let before = was.map(lines).unwrap_or_default();
    let same = now.iter().filter(|l| before.contains(l)).count();
    let copied = own.iter().map(|o| in_a_row(&now, &lines(o))).max();
    same.max(copied.filter(|n| *n >= COPIED).unwrap_or(0)) as u32
}

impl ScriptsDoc {
    /// Whether they are the disc's in part, so that a package with them is
    /// marked as built from it (docs/apps/studio/structure-pack.md, "Built
    /// from your disc"). Nothing else decides it: `false` lets a package
    /// with the map's own lines be handed on.
    pub fn of_the_disc(&self) -> bool {
        self.defines.iter().any(|d| d.kept > 0)
    }

    /// Every definition, one after the other.
    pub fn source(&self) -> String {
        self.defines.iter().map(|d| Self::part(&d.source)).collect()
    }

    fn part(source: &str) -> String {
        format!("{}\n", source.trim_end())
    }

    /// The definition that line `line` (from 1) of [`Self::source`] is in,
    /// with the line's own text.
    pub fn at_line(&self, line: u32) -> Option<(&DefineDoc, &str)> {
        let mut left = line.checked_sub(1)? as usize;
        for d in &self.defines {
            let lines = d.source.trim_end().lines().count().max(1);
            if left < lines {
                return Some((d, d.source.lines().nth(left).unwrap_or_default().trim()));
            }
            left -= lines;
        }
        None
    }

    pub(super) fn check(&self) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        if self.defines.is_empty() {
            return Err("the level's scripts define nothing".into());
        }
        for d in &self.defines {
            if d.kind != SCRIPT && d.kind != GLOBAL {
                return Err(format!("{:?} is not a script or a global", d.kind));
            }
            if !seen.insert((&d.kind, &d.name)) {
                return Err(format!("the {} {} is there twice", d.kind, d.name));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn define(name: &str, source: &str) -> DefineDoc {
        DefineDoc {
            kind: SCRIPT.into(),
            name: name.into(),
            was: None,
            from: None,
            kept: 0,
            source: source.into(),
        }
    }

    #[test]
    fn a_line_of_the_source_is_one_of_a_definition() {
        let doc = ScriptsDoc {
            defines: vec![
                define("one", "(script static void one\n  (sleep 1))\n"),
                define("two", "(script static void two\n  (sleep 2))"),
            ],
            calls: Vec::new(),
        };
        assert_eq!(doc.source().lines().count(), 4);
        let at = |line| doc.at_line(line).map(|(d, text)| (d.name.as_str(), text));
        assert_eq!(at(2), Some(("one", "(sleep 1))")));
        assert_eq!(at(4), Some(("two", "(sleep 2))")));
        assert_eq!((at(0), at(5)), (None, None));
    }

    #[test]
    fn the_lines_that_are_the_maps_own_are_counted() {
        let own = "(script static void one\n  (begin\n    (sleep 30)\n    (invented_wave 1 door)\n    (invented_rest)))\n";
        let other = "(script static void two\n  (sleep 7))\n";
        let kept = |source: &str, was| kept_lines(source, was, &[own, other]);
        // A change of one line leaves the other.
        let changed = "(script static void one\n  (invented_all\n    (sleep 30) 5\n    (invented_wave 2 door)))\n";
        assert_eq!(kept(changed, Some(own)), 1);
        // Written over from end to end: only words any script has are left.
        let over = "(script static void one\n  (begin\n    (sleep 5)\n    (invented_rest)))\n";
        assert_eq!(kept(over, Some(own)), 0);
        // A new one that sleeps as long as one of the map's is no copy of it.
        assert_eq!(kept("(script static void three\n  (sleep 7))\n", None), 0);
        let copy = "(script static void three\n  (begin\n    (sleep 30)\n    (invented_wave 1 door)))\n";
        assert_eq!(kept(copy, None), 2);
    }

    /// The one place that says which scripts are the disc's in part, and the
    /// mark that follows from it.
    #[test]
    fn a_document_with_the_maps_own_lines_is_marked() {
        let mut doc = LevelDoc::blank("example", "scnr:scenarios\\example", 0);
        let own = define("one", "(script static void one\n  (sleep 1))\n");
        doc.scripts = Some(ScriptsDoc { defines: vec![own], calls: Vec::new() });
        let marked = |doc: &LevelDoc| crate::disc_mark::holds(doc.to_toml().unwrap().as_bytes());
        assert!(!marked(&doc), "a script that is all the author's");
        doc.scripts.as_mut().unwrap().defines[0].kept = 1;
        assert!(marked(&doc));
        assert_eq!(LevelDoc::parse(&doc.to_toml().unwrap()).unwrap(), doc);
    }

    #[test]
    fn the_scripts_are_written_and_read_back() {
        let mut doc = LevelDoc::blank("example", "scnr:scenarios\\example", 0);
        assert!(doc.is_empty());
        doc.scripts = Some(ScriptsDoc {
            defines: vec![DefineDoc {
                was: Some(source_hash("(script static void one 0)")),
                ..define("one", "(script static void one\n  (print \"it's \\\"here\\\"\"))\n")
            }],
            calls: vec![CallDoc {
                index: 300,
                name: "invented_pair".into(),
                returns: "void".into(),
                takes: Some(vec!["short".into(), "short".into()]),
            }],
        });
        assert!(!doc.is_empty());
        let text = doc.to_toml().unwrap();
        assert_eq!(LevelDoc::parse(&text).unwrap(), doc, "{text}");

        let twice = doc.scripts.as_mut().unwrap();
        twice.defines.push(twice.defines[0].clone());
        let why = LevelDoc::parse(&doc.to_toml().unwrap()).unwrap_err();
        assert!(why.contains("the script one is there twice"), "{why}");
    }
}
