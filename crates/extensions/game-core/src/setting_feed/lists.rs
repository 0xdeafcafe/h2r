//! The list data point: rows a settings page has only at run time, such as
//! a script's options (docs/extensions/game/adding-ui.md, "Rows that vary").
//!
//! A page file's `lists:` entry ([`crate::ui_kit::inject::settings::ListDoc`])
//! is a repeat over a list: the package build writes `max` setting slots
//! for it, and the feed answers slot `n` from row `n` of the list's
//! source for the record being edited. A [`ListSource`] gives the rows
//! (title, help, the labels of its choices and the index chosen) and takes
//! a choice back. A slot past the rows has none, so the page shows
//! [`ListSource::rows`]`.len()` rows of the `max`.

use std::sync::Arc;

use variants::ext::{self, Ext};

use super::ext_of;

/// One row of a list, for one record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListRow {
    pub title: String,
    pub help: String,
    /// The labels of the choices, in order (at most the list's `choices`).
    pub choices: Vec<String>,
    /// The index of the choice the record has.
    pub index: i32,
}

/// Where a list's rows come from.
pub trait ListSource: std::fmt::Debug + Send + Sync {
    /// The name a page's `lists:` entry gives as its `source`.
    fn name(&self) -> &str;
    /// The rows for the record (the 0x130 bytes being edited).
    fn rows(&self, record: &[u8]) -> Vec<ListRow>;
    /// Chooses choice `index` of row `slot` in `record`, keeping every
    /// other byte. A named error for a slot or index the list lacks.
    fn set(&self, record: &mut [u8], slot: usize, index: i32) -> Result<(), String>;
}

/// The options of the rules script the record's extension block names:
/// one row per option that has a picker, in declaration order.
#[derive(Clone)]
pub struct ScriptOptions {
    resolve: Arc<dyn Fn([u8; 8]) -> Option<Vec<crate::variant_page::OptionRow>> + Send + Sync>,
}

impl std::fmt::Debug for ScriptOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ScriptOptions")
    }
}

/// The source's name in a page file.
pub const SCRIPT_OPTIONS: &str = "script_options";

impl ScriptOptions {
    /// Scripts this machine has: compiled in, or the game-variant store's.
    pub fn new() -> Self {
        Self::with(Arc::new(crate::variant_page::script_options))
    }

    pub fn with(
        resolve: Arc<dyn Fn([u8; 8]) -> Option<Vec<crate::variant_page::OptionRow>> + Send + Sync>,
    ) -> Self {
        Self { resolve }
    }

    /// The block in effect and the option rows with a picker.
    fn of(&self, record: &[u8]) -> Option<(Ext, Vec<crate::variant_page::OptionRow>)> {
        let e = Ext::in_effect(&ext_of(record).ok()?);
        if e.script.mode != ext::Mode::Rules {
            return None;
        }
        let rows = (self.resolve)(e.script.prefix)?
            .into_iter()
            .filter(|r| r.choices().is_some())
            .collect();
        Some((e, rows))
    }
}

impl Default for ScriptOptions {
    fn default() -> Self {
        Self::new()
    }
}

impl ListSource for ScriptOptions {
    fn name(&self) -> &str {
        SCRIPT_OPTIONS
    }

    fn rows(&self, record: &[u8]) -> Vec<ListRow> {
        let Some((e, rows)) = self.of(record) else {
            return Vec::new();
        };
        rows.into_iter()
            .map(|r| ListRow {
                index: r.get(e.script.options) - r.lo,
                choices: r.choices().unwrap_or_default(),
                title: r.label,
                help: r.description,
            })
            .collect()
    }

    fn set(&self, record: &mut [u8], slot: usize, index: i32) -> Result<(), String> {
        let (mut e, rows) = self
            .of(record)
            .ok_or("the record names no script this machine has")?;
        let row = rows
            .get(slot)
            .ok_or_else(|| format!("the script has no option row {slot}"))?;
        let choices = row.choices().map_or(0, |c| c.len() as i32);
        if !(0..choices).contains(&index) {
            return Err(format!("{}: {index} is not one of its {choices} choices", row.label));
        }
        e.script.options = row.set(e.script.options, row.lo + index);
        record[ext::AT..ext::AT + ext::LEN].copy_from_slice(&e.encode());
        Ok(())
    }
}
