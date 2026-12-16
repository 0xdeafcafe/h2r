//! The mode Studio's own game starts in: a game type (a retail type's
//! script), a rules script, a `.h2variant` file or Firefight, chosen in the
//! Game panel next to **Start** or given to `game.start`, and remembered
//! per document (docs/apps/studio/editor-play.md, "Game variants").
//!
//! A mode is only a choice of variant text. [`Mode::variant_text`] is that
//! text, the one `h2 play --editor --game-variant` takes: the same
//! `.h2variant` as the variant route of `game.preview` sends
//! (`api::preview`), and for a script the same writer as the script
//! editor's **Save game variant** ([`rules_edit::game_variant_of`]).
//! `Play::start_own_variant` writes it (`launch::write_variant`) and
//! `Launch::command` adds `--game-variant`.
//!
//! [`Mode::Forge`] and [`Mode::Bots`] are hooks for the map-variant and
//! bots starts: `game.start` parses them, the picker lists neither, and
//! starting them is refused.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use rules::builtin::{Registry, Script};

use crate::app::rules_edit;

/// The built-in Superbounce script's key: its record names the script that
/// turns the Superbounce mode on, with its HUD, readout, guide and assist.
pub const SUPERBOUNCE: &str = "superbounce";

/// What the own game starts as.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The game's own default variant.
    #[default]
    Default,
    /// A `.h2variant` file.
    Variant(PathBuf),
    /// A retail game type's script, by its key (`slayer`, `koth`).
    GameType(String),
    /// A rules script: a key of the built-in set (`siege`), or the path of a
    /// `.rules` file.
    Script(String),
    /// The built-in Firefight director, on its first wave set.
    Firefight,
    /// Hook: a Forge map variant. Not built.
    Forge,
    /// Hook: the bots. Not built.
    Bots,
}

/// One row of the picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub mode: Mode,
    pub label: String,
    pub group: &'static str,
}

/// The built-in scripts, compiled once.
fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(Registry::baked)
}

fn is_path(s: &str) -> bool {
    s.to_ascii_lowercase().ends_with(".rules")
}

fn game_type(key: &str) -> Option<&'static Script> {
    registry().retail_scripts().find(|s| s.key == key)
}

fn script(key: &str) -> Option<&'static Script> {
    registry().script(key)
}

impl Mode {
    /// The names `game.start`'s `mode` takes.
    pub const NAMES: [&'static str; 4] = ["default", "firefight", "forge", "bots"];

    /// The mode `game.start`'s params ask for, or `None` when they name
    /// none. `variant` is a `.h2variant` path, `script` a built-in script's
    /// key, a retail game type's key or a `.rules` path, `mode` one of
    /// [`Self::NAMES`]. More than one, an unknown key or an unknown mode is
    /// an error.
    pub fn from_params(
        variant: Option<&str>,
        script_param: Option<&str>,
        mode: Option<&str>,
    ) -> Result<Option<Mode>, String> {
        let given = [variant, script_param, mode].iter().flatten().count();
        if given > 1 {
            return Err("variant, script and mode are alternatives: give one".into());
        }
        if let Some(path) = variant {
            if path.trim().is_empty() {
                return Err("variant is a .h2variant path, not empty".into());
            }
            return Ok(Some(Mode::Variant(PathBuf::from(path))));
        }
        if let Some(s) = script_param {
            if s == "firefight" {
                return Ok(Some(Mode::Firefight));
            }
            if is_path(s) || script(s).is_some() {
                return Ok(Some(Mode::Script(s.to_owned())));
            }
            if game_type(s).is_some() {
                return Ok(Some(Mode::GameType(s.to_owned())));
            }
            return Err(format!(
                "unknown script {s}: a built-in script's key (firefight, {}), a game type's ({}) or the path of a .rules file",
                keys(Mode::scripts()),
                keys(Mode::game_types()),
            ));
        }
        match mode {
            None => Ok(None),
            Some("default") => Ok(Some(Mode::Default)),
            Some("firefight") => Ok(Some(Mode::Firefight)),
            Some("forge") => Ok(Some(Mode::Forge)),
            Some("bots") => Ok(Some(Mode::Bots)),
            Some(other) => Err(format!("unknown mode {other}: {}", Self::NAMES.join(", "))),
        }
    }

    /// The mode that plays the game type the readiness check names `name`
    /// ("Slayer", "Capture the Flag", "Superbounce"): a retail game type's
    /// script, or the built-in Superbounce script.
    pub fn for_game_type(name: &str) -> Option<Mode> {
        let same = |s: &&Script| s.name.eq_ignore_ascii_case(name);
        if let Some(s) = registry().retail_scripts().find(|s| same(s)) {
            return Some(Mode::GameType(s.key.clone()));
        }
        script(SUPERBOUNCE)
            .filter(|s| same(s))
            .map(|s| Mode::Script(s.key.clone()))
    }

    fn game_types() -> Vec<&'static Script> {
        registry().retail_scripts().collect()
    }

    /// The built-in scripts the picker lists: the list entries, then the
    /// examples they do not repeat.
    fn scripts() -> Vec<&'static Script> {
        let mut out: Vec<&'static Script> = registry().listed().collect();
        for s in registry().examples() {
            if !out.iter().any(|o| o.key == s.key) {
                out.push(s);
            }
        }
        out
    }

    /// A stable name for the mode, which [`Mode::parse_id`] reads back.
    pub fn id(&self) -> String {
        match self {
            Mode::Default => "default".into(),
            Mode::Variant(p) => format!("variant:{}", p.display()),
            Mode::GameType(k) => format!("type:{k}"),
            Mode::Script(s) => format!("script:{s}"),
            Mode::Firefight => "firefight".into(),
            Mode::Forge => "forge".into(),
            Mode::Bots => "bots".into(),
        }
    }

    pub fn parse_id(id: &str) -> Option<Mode> {
        Some(match id {
            "default" => Mode::Default,
            "firefight" => Mode::Firefight,
            "forge" => Mode::Forge,
            "bots" => Mode::Bots,
            _ => {
                let (kind, rest) = id.split_once(':')?;
                match kind {
                    "variant" => Mode::Variant(PathBuf::from(rest)),
                    "type" => Mode::GameType(rest.to_owned()),
                    "script" => Mode::Script(rest.to_owned()),
                    _ => return None,
                }
            }
        })
    }

    /// The name the picker button shows.
    pub fn label(&self) -> String {
        let file = |p: &Path| {
            p.file_name()
                .map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned())
        };
        let named = |s: Option<&Script>, key: &str| s.map_or_else(|| key.to_owned(), |s| s.name.clone());
        match self {
            Mode::Default => "Map default".into(),
            Mode::Variant(p) => file(p),
            Mode::GameType(k) => named(game_type(k), k),
            Mode::Script(s) if is_path(s) => file(Path::new(s)),
            Mode::Script(s) => named(script(s), s),
            Mode::Firefight => "Firefight".into(),
            Mode::Forge => "Forge map variant".into(),
            Mode::Bots => "Bots".into(),
        }
    }

    /// One alphabetical list in Game content and both play pickers.
    /// Record formats and engine capabilities do not define UI categories.
    pub fn catalogue() -> Vec<Entry> {
        let mut out = vec![Entry {
            mode: Mode::Default,
            label: Mode::Default.label(),
            group: "Default",
        }];
        let mut add = |mode: Mode| {
            out.push(Entry { label: mode.label(), mode, group: "Rules" });
        };
        for s in Self::game_types() {
            add(Mode::GameType(s.key.clone()));
        }
        for s in Self::scripts() {
            add(Mode::Script(s.key.clone()));
        }
        add(Mode::Firefight);
        out[1..].sort_by_cached_key(|e| e.label.to_lowercase());
        out
    }

    /// The editor's label can differ from the script header (examples
    /// use file keys). Match the exact baked source to open the right one.
    pub fn starter(&self) -> Option<String> {
        let source = match self {
            Mode::GameType(key) => &game_type(key)?.source,
            Mode::Script(key) => &script(key)?.source,
            Mode::Firefight => return Some("Firefight".into()),
            _ => return None,
        };
        rules_edit::starters().into_iter().find(|(_, src)| *src == source.as_str()).map(|(name, _)| name)
    }

    /// The `.h2variant` text the game starts with: `None` for the default.
    pub fn variant_text(&self) -> Result<Option<String>, String> {
        match self {
            Mode::Default => Ok(None),
            Mode::Variant(path) => {
                let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
                variants::portable::import(&text).map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(Some(text))
            }
            Mode::GameType(key) => {
                let s = game_type(key).ok_or_else(|| format!("no game type {key}"))?;
                Ok(Some(rules_edit::game_variant_file(&s.source)?.1))
            }
            Mode::Script(s) if is_path(s) => script_file(Path::new(s)).map(Some),
            Mode::Script(key) => {
                let s = script(key).ok_or_else(|| format!("no built-in script {key}"))?;
                Ok(Some(match &s.preset {
                    Some(name) => rules_edit::preset_variant_file(&s.source, name)?.1,
                    None => rules_edit::game_variant_file(&s.source)?.1,
                }))
            }
            Mode::Firefight => {
                let record = hopper_edit::choices::default_firefight_record()?;
                Ok(Some(variants::portable::export(&record)))
            }
            Mode::Forge => Err("starting in a Forge map variant is not built yet".into()),
            Mode::Bots => Err("starting with bots is not built yet".into()),
        }
    }
}

/// The variant of a `.rules` file; the modules it `use`s are read from
/// beside it.
fn script_file(path: &Path) -> Result<String, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let root = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let read = |name: &str| std::fs::read_to_string(dir.join(name)).ok();
    let (ir, _) = rules::ship_files(&root, &src, &read).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(rules_edit::game_variant_of(&ir, None)?.1)
}

fn keys(list: Vec<&Script>) -> String {
    list.iter().map(|s| s.key.as_str()).collect::<Vec<_>>().join(", ")
}

/// Each document's mode, by the open map's name.
#[derive(Debug, Default)]
pub struct Modes {
    by_document: HashMap<String, Mode>,
    pub(super) setups: HashMap<String, super::setup::Setup>,
    /// The last mode chosen for any document.
    last: Option<Mode>,
}

impl Modes {
    pub fn get(&self, document: &str) -> Mode {
        self.by_document.get(document).cloned().unwrap_or_default()
    }

    pub fn set(&mut self, document: &str, mode: Mode) {
        if mode == Mode::Default {
            self.by_document.remove(document);
        } else {
            self.last = Some(mode.clone());
            self.by_document.insert(document.to_owned(), mode);
        }
    }

    /// The game type **Launch** starts a multiplayer level in: the
    /// document's, else the last one chosen, else Slayer.
    pub fn launch_mode(&self, document: &str) -> Mode {
        match self.get(document) {
            Mode::Default => self.last.clone().unwrap_or_else(|| Mode::GameType(SLAYER.into())),
            mode => mode,
        }
    }
}

/// The game type **Launch** starts in when none was chosen.
pub const SLAYER: &str = "slayer";

#[cfg(test)]
mod tests;
