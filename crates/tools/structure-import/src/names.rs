//! What a material's name says (the Halo 2 Editing Kit's rules,
//! docs/apps/studio/structure-import.md, "Material names").
//!
//! A name is read in four steps: lightmap parameters (`lm:2.5`) at either
//! end are taken off; Blender's duplicate suffix (`.001`) is taken off;
//! the symbols that trail the rest (`glass%`, `wall!@`) are collected; what
//! is left, lower case, is the base name, the name of a shader. A base that
//! starts with `+` may name a special material (`+portal`, `+sky`).

/// The characters that, at the end of a name, are symbols.
const SYMBOLS: &str = "%#?!@*$^-&=.;)><|~({}[";

/// The lightmap parameters a name may carry.
const LIGHTMAP: [&str; 4] = ["lm", "lp", "hl", "ds"];

/// A special material, named by a `+` base.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    /// A portal between clusters.
    Portal,
    /// The sky, with its number when the name gives one (`+sky1`).
    Sky(Option<u32>),
    /// A seam sealer: collides, is not drawn.
    SeamSealer,
    /// A weather polygon.
    WeatherPoly,
    /// A media (water) surface.
    Media,
    /// A surface the build leaves out.
    Unused,
}

/// A material name, read.
#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    /// The shader collection prefix: the first word, when a space and more
    /// follow it (`city metal_roof`). A `+` special name has none.
    pub collection: Option<String>,
    /// The name without its lightmap parameters, suffix, symbols and
    /// collection prefix, trimmed and lower case.
    pub base: String,
    pub special: Option<Special>,
    /// The trailing symbols, in the order the name has them, each once.
    pub symbols: Vec<char>,
    /// The lightmap parameters, as (key, value), in the order the name has
    /// them.
    pub lightmap: Vec<(String, f32)>,
}

/// Reads `name`.
pub fn parse(name: &str) -> Name {
    let (rest, lightmap) = take_lightmap(name);
    let rest = strip_duplicate(rest.trim());
    let (rest, symbols) = take_symbols(rest);
    let whole = rest.trim().to_lowercase();
    let special = special_of(&whole);
    let (collection, base) = match whole.split_once(char::is_whitespace) {
        Some((prefix, rest)) if special.is_none() && !whole.starts_with('+') && !rest.trim().is_empty() => {
            (Some(prefix.to_string()), rest.trim().to_string())
        }
        _ => (None, whole),
    };
    Name {
        collection,
        base,
        special,
        symbols,
        lightmap,
    }
}

/// A token `lm:<n>` and the like: its key and number.
fn parameter(token: &str) -> Option<(String, f32)> {
    let (key, value) = token.split_once(':')?;
    if !LIGHTMAP.contains(&key) {
        return None;
    }
    let n: f32 = value.parse().ok()?;
    Some((key.to_string(), n))
}

/// The name with the parameter tokens at its start and end taken off, and
/// those tokens in name order.
fn take_lightmap(name: &str) -> (String, Vec<(String, f32)>) {
    let mut tokens: Vec<&str> = name.split_whitespace().collect();
    let mut head = Vec::new();
    let mut tail = Vec::new();
    while let Some(p) = tokens.first().and_then(|t| parameter(t)) {
        head.push(p);
        tokens.remove(0);
    }
    while let Some(p) = tokens.last().and_then(|t| parameter(t)) {
        tail.push(p);
        tokens.pop();
    }
    tail.reverse();
    head.extend(tail);
    (tokens.join(" "), head)
}

/// `s` without a trailing `.` and three digits (Blender's duplicate suffix).
pub(crate) fn strip_duplicate(s: &str) -> &str {
    let b = s.as_bytes();
    if b.len() >= 4 && b[b.len() - 4] == b'.' && b[b.len() - 3..].iter().all(u8::is_ascii_digit) {
        &s[..s.len() - 4]
    } else {
        s
    }
}

/// `s` without its trailing symbols, and those in name order, each once.
fn take_symbols(s: &str) -> (&str, Vec<char>) {
    let mut rest = s.trim_end();
    let mut found = Vec::new();
    while let Some(c) = rest.chars().last().filter(|c| SYMBOLS.contains(*c)) {
        found.push(c);
        rest = rest[..rest.len() - c.len_utf8()].trim_end();
    }
    found.reverse();
    let mut once = Vec::new();
    for c in found {
        if !once.contains(&c) {
            once.push(c);
        }
    }
    (rest, once)
}

/// The special a base names, if it does.
fn special_of(base: &str) -> Option<Special> {
    let word = base.strip_prefix('+')?;
    match word {
        "portal" => Some(Special::Portal),
        "sky" => Some(Special::Sky(None)),
        "seamsealer" => Some(Special::SeamSealer),
        "weatherpoly" => Some(Special::WeatherPoly),
        "media" => Some(Special::Media),
        "unused" => Some(Special::Unused),
        _ => {
            let digits = word.strip_prefix("sky")?;
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            Some(Special::Sky(digits.parse().ok()))
        }
    }
}

impl Name {
    fn has_any(&self, set: &[char]) -> bool {
        self.symbols.iter().any(|c| set.contains(c))
    }

    /// Whether the faces are drawn: not a special, and no `@ * $ . ;`.
    pub fn drawn(&self) -> bool {
        self.special.is_none() && !self.has_any(&['@', '*', '$', '.', ';'])
    }

    /// Whether the faces collide: not a portal, weather polygon, media or
    /// unused special (a sky and a seam sealer do), and no `! $ . ;`.
    pub fn collides(&self) -> bool {
        let special = matches!(
            self.special,
            Some(Special::Portal | Special::WeatherPoly | Special::Media | Special::Unused)
        );
        !special && !self.has_any(&['!', '$', '.', ';'])
    }

    /// The name as the whole: the collection prefix, a space and the base.
    pub fn full(&self) -> String {
        match &self.collection {
            Some(c) => format!("{c} {}", self.base),
            None => self.base.clone(),
        }
    }

    /// Whether the faces are seen from both sides: `%`, `?` or `-`.
    pub fn two_sided(&self) -> bool {
        self.has_any(&['%', '?', '-'])
    }

    /// Whether the collision is not drawn: `@` or `*`.
    pub fn invisible(&self) -> bool {
        self.has_any(&['@', '*'])
    }

    /// Whether the collision can be climbed: `^`.
    pub fn climbable(&self) -> bool {
        self.has_any(&['^'])
    }

    /// Whether the faces break: `-`.
    pub fn breakable(&self) -> bool {
        self.has_any(&['-'])
    }

    /// Whether the faces cast no real-time shadow: `=`.
    pub fn no_shadow(&self) -> bool {
        self.has_any(&['='])
    }

    /// Whether a portal lets sight and sound one way only: `<`.
    pub fn one_way(&self) -> bool {
        self.has_any(&['<'])
    }

    /// Whether a portal is a door: `|`.
    pub fn door(&self) -> bool {
        self.has_any(&['|'])
    }

    /// Whether a portal blocks sight: `~`.
    pub fn blocks_sight(&self) -> bool {
        self.has_any(&['~'])
    }

    /// Whether a portal blocks sound: `}` or `&`.
    pub fn blocks_sound(&self) -> bool {
        self.has_any(&['}', '&'])
    }

    /// The symbols read that still change nothing, in name order. `-` is
    /// here for its breaking, which the import does not do; its two-sided
    /// part does take effect.
    pub fn inert(&self) -> Vec<char> {
        let inert = ['#', ')', '>', '(', '{', '[', '-'];
        self.symbols.iter().copied().filter(|c| inert.contains(c)).collect()
    }
}

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
