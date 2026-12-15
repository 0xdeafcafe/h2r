//! Declared UE project defaults from shipped configuration, without asset-name
//! inference. Blueprint defaults remain a separate typed package lookup.

use std::collections::BTreeMap;

use crate::Pak;

const MAX_FILE_BYTES: u64 = 8 << 20;
const MAX_LINES: usize = 1 << 20;
const MAPS: &str = "/Script/EngineSettings.GameMapsSettings";

/// A configuration value together with the source that declared it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    /// Path in the pak index (or caller's explicit layer identity).
    pub file: String,
    /// One-based line number.
    pub line: usize,
    /// Value after UE's surrounding-double-quote handling.
    pub value: String,
}

/// Parsed sections preserve every active array element and its provenance.
#[derive(Clone, Debug, Default)]
pub struct Ini {
    sections: BTreeMap<String, BTreeMap<String, Vec<Assignment>>>,
}

fn identity(value: &str) -> String {
    value.to_ascii_lowercase()
}

fn unquote(value: &str) -> Result<String, String> {
    let value = value.trim();
    if let Some(inner) = value.strip_prefix('"') {
        let inner = inner
            .strip_suffix('"')
            .ok_or("unterminated quoted UE config value")?;
        let mut out = String::new();
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            let next = chars.next().ok_or("trailing UE config escape")?;
            match next {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                _ => {
                    out.push('\\');
                    out.push(next);
                }
            }
        }
        Ok(out)
    } else {
        Ok(value.to_owned())
    }
}

impl Ini {
    /// Apply one explicitly ordered config layer. Scalar assignments replace
    /// previous values; + adds uniquely, . appends, - removes equal values,
    /// and ! clears an array. Section and key identities are ASCII-insensitive.
    pub fn apply(&mut self, file: &str, text: &str) -> Result<(), String> {
        if text.len() > MAX_FILE_BYTES as usize {
            return Err("UE config file exceeds byte limit".into());
        }
        let mut section: Option<String> = None;
        for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            if index >= MAX_LINES {
                return Err("UE config exceeds line limit".into());
            }
            let line = line.trim();
            if line.is_empty() || line.starts_with([';', '#']) {
                continue;
            }
            if line.starts_with('[') {
                let name = line
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .ok_or_else(|| format!("{file}:{}: malformed section", index + 1))?
                    .trim();
                if name.is_empty() {
                    return Err(format!("{file}:{}: empty section", index + 1));
                }
                section = Some(identity(name));
                continue;
            }
            let Some((raw_key, raw_value)) = line.split_once('=') else {
                return Err(format!(
                    "{file}:{}: expected UE config assignment",
                    index + 1
                ));
            };
            let section = section
                .as_ref()
                .ok_or_else(|| format!("{file}:{}: assignment has no section", index + 1))?;
            let raw_key = raw_key.trim();
            let (op, key) = match raw_key.chars().next() {
                Some(op @ ('+' | '.' | '-' | '!')) => (op, raw_key[1..].trim()),
                _ => ('=', raw_key),
            };
            if key.is_empty() {
                return Err(format!("{file}:{}: empty key", index + 1));
            }
            let value = unquote(raw_value).map_err(|e| format!("{file}:{}: {e}", index + 1))?;
            let row = Assignment {
                file: file.to_owned(),
                line: index + 1,
                value,
            };
            let values = self
                .sections
                .entry(section.clone())
                .or_default()
                .entry(identity(key))
                .or_default();
            match op {
                '=' => {
                    values.clear();
                    values.push(row);
                }
                '+' => {
                    if !values.iter().any(|old| old.value == row.value) {
                        values.push(row)
                    }
                }
                '.' => values.push(row),
                '-' => values.retain(|old| old.value != row.value),
                '!' => values.clear(),
                _ => unreachable!(),
            }
        }
        Ok(())
    }

    /// Active values for one named source field.
    pub fn values(&self, section: &str, key: &str) -> &[Assignment] {
        self.sections
            .get(&identity(section))
            .and_then(|s| s.get(&identity(key)))
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// One declared scalar. Multiple array elements are not silently reduced
    /// to a selected class or map.
    pub fn scalar(&self, section: &str, key: &str) -> Result<Option<&Assignment>, String> {
        match self.values(section, key) {
            [] => Ok(None),
            [value] => Ok(Some(value)),
            _ => Err(format!(
                "config field {section}.{key} contains multiple values"
            )),
        }
    }
}

/// A source-declared soft class reference, not a guessed Blueprint package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassReference {
    /// Complete source object path, including its named class export.
    pub path: String,
    /// The original config assignment for diagnostics and reproducibility.
    pub declared: Assignment,
}

fn class_reference(value: Option<&Assignment>) -> Result<Option<ClassReference>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let raw = value.value.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("None") {
        return Ok(None);
    }
    let path = if let Some((kind, quoted)) = raw.split_once('\'') {
        if !matches!(kind, "Class" | "BlueprintGeneratedClass" | "SoftClassPath") {
            return Err(format!(
                "unsupported declared class reference kind {kind:?}"
            ));
        }
        quoted
            .strip_suffix('\'')
            .ok_or("unterminated declared class reference")?
    } else {
        raw
    };
    if !(path.starts_with("/Game/") || path.starts_with("/Script/"))
        || !path.contains('.')
        || path.split('/').any(|p| p == "." || p == "..")
        || path.contains(['\0', '\r', '\n'])
    {
        return Err(format!("invalid declared soft class path {path:?}"));
    }
    Ok(Some(ClassReference {
        path: path.to_owned(),
        declared: value.clone(),
    }))
}

/// Source Engine-config layers and the maps/settings values they declare.
#[derive(Clone, Debug)]
pub struct ProjectConfig {
    /// Successfully applied layers, in source hierarchy order.
    pub layers: Vec<String>,
    /// Parsed configuration for other typed source-field queries.
    pub ini: Ini,
}

fn valid_segment(segment: &str) -> bool {
    !segment.is_empty() && segment != "." && segment != ".." && !segment.contains(['/', '\\', '\0'])
}

impl ProjectConfig {
    /// Read the standard shipped Engine-config hierarchy for an explicit
    /// project root and platform. Generated/user config is not silently
    /// injected; callers can apply any explicit additional layer with Ini.
    pub fn from_pak(pak: &mut Pak, project: &str, platform: &str) -> Result<Self, String> {
        if !valid_segment(project) || !valid_segment(platform) {
            return Err("invalid UE project/platform config identity".into());
        }
        let paths = [
            "Engine/Config/Base.ini".to_owned(),
            "Engine/Config/BaseEngine.ini".to_owned(),
            format!("Engine/Config/{platform}/Base{platform}Engine.ini"),
            format!("{project}/Config/DefaultEngine.ini"),
            format!("Engine/Config/{platform}/{platform}Engine.ini"),
            format!("{project}/Config/{platform}/{platform}Engine.ini"),
        ];
        let mut result = Self {
            layers: Vec::new(),
            ini: Ini::default(),
        };
        let mut project_default = false;
        for path in paths {
            let entries: Vec<_> = pak
                .entries()
                .iter()
                .filter(|e| e.name.eq_ignore_ascii_case(&path))
                .map(|e| (e.name.clone(), e.uncompressed))
                .collect();
            if entries.len() > 1 {
                return Err(format!("ambiguous UE config path {path}"));
            }
            let Some((name, size)) = entries.first() else {
                continue;
            };
            if *size > MAX_FILE_BYTES {
                return Err(format!("UE config exceeds byte limit: {name}"));
            }
            let bytes = pak.read_entry(name).map_err(|e| format!("{name}: {e}"))?;
            let text = decode_text(&bytes)?;
            result.ini.apply(name, &text)?;
            result.layers.push(name.clone());
            project_default |=
                path.eq_ignore_ascii_case(&format!("{project}/Config/DefaultEngine.ini"));
        }
        if !project_default {
            return Err(format!(
                "source pak has no declared {project}/Config/DefaultEngine.ini"
            ));
        }
        Ok(result)
    }

    /// The project's declared default game-mode class, if not explicitly None.
    pub fn game_mode(&self) -> Result<Option<ClassReference>, String> {
        class_reference(self.ini.scalar(MAPS, "GlobalDefaultGameMode")?)
    }

    /// A separately declared dedicated-server game mode.
    pub fn server_game_mode(&self) -> Result<Option<ClassReference>, String> {
        class_reference(self.ini.scalar(MAPS, "GlobalDefaultServerGameMode")?)
    }

    /// A pawn override explicitly assigned in that exact class's config
    /// section. Otherwise the caller must read the game-mode's Blueprint CDO;
    /// an absent field is not evidence for a particular pawn asset.
    pub fn pawn_for_class(&self, class: &ClassReference) -> Result<Option<ClassReference>, String> {
        class_reference(self.ini.scalar(&class.path, "DefaultPawnClass")?)
    }
}

fn decode_text(bytes: &[u8]) -> Result<String, String> {
    if let Some(body) = bytes.strip_prefix(&[0xff, 0xfe]) {
        if body.len() % 2 != 0 {
            return Err("truncated UTF-16 UE config".into());
        }
        let words: Vec<_> = body
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .collect();
        String::from_utf16(&words).map_err(|_| "invalid UTF-16 UE config".into())
    } else {
        std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
            .map(str::to_owned)
            .map_err(|_| "invalid UTF-8 UE config".into())
    }
}

#[cfg(test)]
#[path = "project_config_tests.rs"]
mod tests;
