//! Who says a dialogue sound, by its tag path, and a subtitle as what is
//! said.

use serde_json::{Value, json};

/// A game character the clone knows how to find. The rules are matched
/// against `snd!` tag paths under `sound\dialog\` (lowercase, backslashes).
#[derive(Clone, Copy, Debug)]
pub struct Character {
    pub id: &'static str,
    pub name: &'static str,
    /// Paths the character's tags start with.
    pub prefixes: &'static [&'static str],
    /// Directory names under `sound\dialog\` any of which marks the
    /// character's tags.
    pub folders: &'static [&'static str],
    /// Speaker codes: a tag whose last path part ends in `_<code>` (and
    /// digits) is the character's.
    pub codes: &'static [&'static str],
}

/// The characters, first match wins. The folders and codes are the
/// naming Halo 2's dialogue tags are believed to use; they are not yet
/// checked against a disc. `voice.characters` lists the speaker codes and
/// folders a disc has, so this table can be put right from the first live
/// run (docs/apps/studio/voice-cloning.md, "Naming a character").
pub const CHARACTERS: &[Character] = &[
    Character {
        id: "announcer",
        name: "Multiplayer announcer",
        prefixes: &[r"sound\dialog\multiplayer\"],
        folders: &["announcer"],
        codes: &[],
    },
    Character {
        id: "masterchief",
        name: "Master Chief",
        prefixes: &[],
        folders: &["masterchief", "master_chief", "chief", "spartan"],
        codes: &["mas", "chf", "mc"],
    },
    Character {
        id: "arbiter",
        name: "Arbiter",
        prefixes: &[],
        folders: &["arbiter", "dervish"],
        codes: &["arb", "der"],
    },
    Character {
        id: "cortana",
        name: "Cortana",
        prefixes: &[],
        folders: &["cortana"],
        codes: &["cor"],
    },
    Character {
        id: "johnson",
        name: "Sergeant Johnson",
        prefixes: &[],
        folders: &["johnson", "sergeant_johnson"],
        codes: &["jon", "jhn", "joh"],
    },
    Character {
        id: "guiltyspark",
        name: "343 Guilty Spark",
        prefixes: &[],
        folders: &["monitor", "guilty_spark", "343_guilty_spark"],
        codes: &["gsp", "spk", "mon"],
    },
    Character {
        id: "miranda",
        name: "Commander Miranda Keyes",
        prefixes: &[],
        folders: &["miranda", "miranda_keyes"],
        codes: &["mir", "kys"],
    },
    Character {
        id: "hood",
        name: "Lord Hood",
        prefixes: &[],
        folders: &["hood", "lord_hood"],
        codes: &["hod", "hoo"],
    },
    Character {
        id: "tartarus",
        name: "Tartarus",
        prefixes: &[],
        folders: &["tartarus"],
        codes: &["tar"],
    },
    Character {
        id: "truth",
        name: "Prophet of Truth",
        prefixes: &[],
        folders: &["truth", "prophet_of_truth"],
        codes: &["tru", "pot"],
    },
    Character {
        id: "gravemind",
        name: "Gravemind",
        prefixes: &[],
        folders: &["gravemind"],
        codes: &["grv", "gra"],
    },
];

/// The character `id`.
pub fn character(id: &str) -> Option<&'static Character> {
    CHARACTERS.iter().find(|c| c.id == id)
}

/// Who says the dialogue sound `tag`, when its path tells.
pub fn character_of(tag: &str) -> Option<&'static Character> {
    let tag = content::package::short_path(tag);
    CHARACTERS.iter().find(|c| Rules::of(c).matches(tag))
}

/// `name` as the rules see it: lowercase, backslashes.
pub fn norm(name: &str) -> String {
    name.trim().to_ascii_lowercase().replace('/', "\\")
}

/// Whether `tag` is a dialogue sound.
pub fn is_dialogue(tag: &str) -> bool {
    content::package::short_path(&norm(tag)).starts_with(r"sound\dialog\")
}

/// The leaf of a tag path.
pub fn leaf(tag: &str) -> &str {
    tag.rsplit('\\').next().unwrap_or(tag)
}

/// A leaf's speaker code: the letters after its last `_`, digits after
/// them allowed (`l01_0010_jon` and `l01_0010_jon2` are `jon`).
pub fn speaker_code(tag: &str) -> Option<String> {
    let n = norm(tag);
    let (_, last) = leaf(&n).rsplit_once('_')?;
    let letters = last.trim_end_matches(|c: char| c.is_ascii_digit());
    (2..=4)
        .contains(&letters.len())
        .then_some(letters)
        .filter(|l| l.chars().all(|c| c.is_ascii_lowercase()))
        .map(str::to_owned)
}

/// The rules a dataset is built by: a character's, or ones given.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    pub prefixes: Vec<String>,
    pub folders: Vec<String>,
    pub codes: Vec<String>,
    /// Text any part of the path holds (given rules only).
    pub contains: Vec<String>,
}

impl Rules {
    pub fn of(c: &Character) -> Rules {
        let own = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect();
        Rules {
            prefixes: own(c.prefixes),
            folders: own(c.folders),
            codes: own(c.codes),
            contains: Vec::new(),
        }
    }

    /// Rules from `paths`: each a piece of a tag path (`dialog\combat\elite`).
    pub fn paths(paths: &[String]) -> Rules {
        Rules {
            contains: paths
                .iter()
                .map(|p| norm(p))
                .filter(|p| !p.is_empty())
                .collect(),
            ..Rules::default()
        }
    }

    /// Whether `tag` is a dialogue sound these rules pick.
    pub fn matches(&self, tag: &str) -> bool {
        let n = norm(tag);
        let Some(rest) = n.strip_prefix(r"sound\dialog\") else {
            return false;
        };
        if self.prefixes.iter().any(|p| n.starts_with(p.as_str())) {
            return true;
        }
        if self.contains.iter().any(|p| n.contains(p.as_str())) {
            return true;
        }
        let dirs: Vec<&str> = rest.split('\\').collect();
        let dirs = &dirs[..dirs.len().saturating_sub(1)];
        if dirs.iter().any(|d| self.folders.iter().any(|f| f == d)) {
            return true;
        }
        speaker_code(&n).is_some_and(|c| self.codes.contains(&c))
    }

    pub fn json(&self) -> Value {
        json!({
            "prefixes": self.prefixes,
            "folders": self.folders,
            "codes": self.codes,
            "paths": self.contains,
        })
    }
}

/// A group of dialogue sounds that seem to share a speaker: a speaker code
/// at the end of the tag name, else the first two folders under
/// `sound\dialog\`. For `voice.characters`, to put [`CHARACTERS`] right.
pub fn speaker_of(tag: &str) -> Option<(&'static str, String)> {
    let n = norm(tag);
    let rest = n.strip_prefix(r"sound\dialog\")?;
    if let Some(c) = speaker_code(&n) {
        return Some(("code", c));
    }
    let dirs: Vec<&str> = rest.split('\\').collect();
    let dirs = &dirs[..dirs.len().saturating_sub(1)];
    (!dirs.is_empty()).then(|| {
        (
            "folder",
            dirs.iter().take(2).copied().collect::<Vec<_>>().join("\\"),
        )
    })
}

/// A subtitle as training text: whitespace collapsed, `[stage directions]`
/// and a leading `Speaker:` taken off. `None` when nothing is left.
pub fn clean_text(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    for c in s.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    let mut t = out.split_whitespace().collect::<Vec<_>>().join(" ");
    // A speaker's name: up to three capitalised words ("Cortana", "Sgt.
    // Johnson"), not the start of a sentence ("Note this: ...").
    if let Some((who, rest)) = t.split_once(": ")
        && who.len() <= 24
        && (1..=3).contains(&who.split(' ').count())
        && who.split(' ').all(|w| {
            w.chars()
                .next()
                .is_some_and(|c| c.is_uppercase() || c.is_ascii_digit())
        })
        && who
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '\'' | '-'))
    {
        t = rest.trim().to_owned();
    }
    (!t.is_empty()).then_some(t)
}
