//! What a level's author changed of the map's own scripts, in the level
//! document: the source of each definition that is not the map's.
//!
//! ```toml
//! [[scripts.define]]
//! kind = "script"
//! name = "opening"
//! was = "0f1e2d3c4b5a6978"      # the map's own source of it, hashed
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
//! A definition with no `was` is new. The build compiles the source into the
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
    pub source: String,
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

impl ScriptsDoc {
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
