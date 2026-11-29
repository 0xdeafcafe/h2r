//! The setting feed: what answers the retail editor's setter and getter
//! for the setting numbers of ours (docs/game/adding-ui.md, "Add a
//! setting row", "Feed a value from Rust").
//!
//! A page file of `content/ui/settings/` (`ui_kit::inject::settings`) gives
//! each setting a number past the record's own and a `feed` naming where
//! its value lives:
//!
//! | Feed | The value | Who else reads it |
//! |---|---|---|
//! | `ext.<field>` | a field of the record's extension block ([`variants::ext`], `+0x10c`) | the sim, Studio, `variants.get` |
//! | `store.<key>` | a [`settings::Store`] setting | `h2 settings get/set`, the settings file |
//!
//! [`Feed::get`] and [`Feed::set`] are the whole feed: they read and write
//! the record bytes or the store, so the page, `h2 settings` and the record
//! agree because there is one copy of each value. A retail setting number
//! is never ours ([`Feed::owns`] is false for it), so the setter and getter
//! hooks answer ours and leave the rest to the retail code.
//!
//! Not here: the guest hooks on the setter (`0x2373be`, EAX setting, EBX
//! value, ESI record) and on its getter. Neither has a hook point or a
//! known return convention yet; they call these two functions once they do.

use std::collections::BTreeMap;

use settings::{Kind as DefKind, Store, Value};
use variants::ext::{self, Ext};
use variants::record::RECORD_SIZE;

use crate::ui_kit::inject::settings::{SettingDoc, SettingsDoc};

/// A field of the extension block a row can feed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Gravity,
    Damage,
    Shield,
    Health,
    Speed,
    UnlimitedGrenades,
    TeamSize,
}

impl Field {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "gravity" => Self::Gravity,
            "damage" => Self::Damage,
            "shield" => Self::Shield,
            "health" => Self::Health,
            "speed" => Self::Speed,
            "unlimited_grenades" => Self::UnlimitedGrenades,
            "team_size" => Self::TeamSize,
            _ => return None,
        })
    }

    pub fn get(self, e: &Ext) -> i32 {
        match self {
            Self::Gravity => e.gravity.into(),
            Self::Damage => e.damage.into(),
            Self::Shield => e.shield.into(),
            Self::Health => e.health.into(),
            Self::Speed => e.speed.into(),
            Self::UnlimitedGrenades => e.unlimited_grenades.into(),
            Self::TeamSize => e.team_size.into(),
        }
    }

    /// Sets the field, refusing a value the block cannot hold
    /// ([`Ext::out_of_range`]).
    pub fn set(self, e: &mut Ext, v: i32) -> Result<(), String> {
        let word = |v: i32| u16::try_from(v).map_err(|_| format!("{v} does not fit a percent"));
        let mut next = *e;
        match self {
            Self::Gravity => next.gravity = word(v)?,
            Self::Damage => next.damage = word(v)?,
            Self::Shield => next.shield = word(v)?,
            Self::Health => next.health = word(v)?,
            Self::Speed => next.speed = word(v)?,
            Self::UnlimitedGrenades => match v {
                0 | 1 => next.unlimited_grenades = v == 1,
                _ => return Err(format!("{v}: 0 or 1")),
            },
            Self::TeamSize => {
                next.team_size =
                    u8::try_from(v).map_err(|_| format!("{v} does not fit a team size"))?
            }
        }
        if let Some(what) = next.out_of_range() {
            return Err(format!("{v} is out of range for {what}"));
        }
        *e = next;
        Ok(())
    }
}

/// Where a row's value lives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Ext(Field),
    Store(String),
}

impl Source {
    /// The source a `feed:` names (`ext.gravity`, `store.graphics.fov`).
    pub fn parse(feed: &str) -> Result<Self, String> {
        if let Some(field) = feed.strip_prefix("ext.") {
            return Field::parse(field)
                .map(Self::Ext)
                .ok_or_else(|| format!("feed {feed:?}: no extension field {field:?}"));
        }
        match feed.strip_prefix("store.") {
            Some(key) if !key.is_empty() => Ok(Self::Store(key.to_owned())),
            _ => Err(format!("feed {feed:?}: ext.<field> or store.<key>")),
        }
    }
}

/// One of our settings: its number's source and its doc.
#[derive(Clone, Debug)]
pub struct Row {
    pub source: Source,
    pub doc: SettingDoc,
}

/// Our setting numbers and where each one's value is.
#[derive(Clone, Debug, Default)]
pub struct Feed {
    rows: BTreeMap<u32, Row>,
}

fn ext_of(record: &[u8]) -> Result<[u8; ext::LEN], String> {
    record
        .get(ext::AT..ext::AT + ext::LEN)
        .and_then(|b| b.try_into().ok())
        .ok_or_else(|| format!("a record is {RECORD_SIZE} bytes, not {}", record.len()))
}

impl Feed {
    /// The feed of these pages, a named error for a feed that is nothing.
    pub fn new(docs: &[SettingsDoc]) -> Result<Self, String> {
        crate::ui_kit::inject::settings::check_all(docs)?;
        let mut rows = BTreeMap::new();
        for d in docs {
            for s in &d.settings {
                let source =
                    Source::parse(&s.feed).map_err(|e| format!("{}: {}: {e}", d.page, s.key))?;
                rows.insert(
                    s.number,
                    Row {
                        source,
                        doc: s.clone(),
                    },
                );
            }
        }
        Ok(Self { rows })
    }

    /// The feed of the settings files the loaded packages carry, each as
    /// its file name (the page) and text.
    pub fn from_files<'a>(
        files: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, String> {
        let docs = files
            .into_iter()
            .map(|(name, text)| SettingsDoc::parse(name, text))
            .collect::<Result<Vec<_>, _>>()?;
        Self::new(&docs)
    }

    /// Whether `number` is one of ours.
    pub fn owns(&self, number: u32) -> bool {
        self.rows.contains_key(&number)
    }

    pub fn row(&self, number: u32) -> Option<&Row> {
        self.rows.get(&number)
    }

    pub fn rows(&self) -> impl Iterator<Item = (u32, &Row)> {
        self.rows.iter().map(|(n, r)| (*n, r))
    }

    /// The value of setting `number`, read from `record` (the 0x130 bytes
    /// being edited) or the store (the value a row shows, which for a
    /// setting that applies at restart is the saved one). `None` for a number not ours or a store
    /// key the store lacks.
    pub fn get(&self, number: u32, record: &[u8], store: &Store) -> Option<i32> {
        match &self.rows.get(&number)?.source {
            Source::Ext(field) => Some(field.get(&Ext::in_effect(&ext_of(record).ok()?))),
            Source::Store(key) => match store.state(key)?.shown {
                Value::Bool(b) => Some(b.into()),
                Value::Int(i) => i32::try_from(i).ok(),
            },
        }
    }

    /// Stores `value` for setting `number`: in `record`'s block (the CRC
    /// kept by [`Ext::encode`]) or the store. A value the row does not
    /// offer, or the block or the setting cannot hold, is a named error
    /// and changes nothing.
    pub fn set(
        &self,
        number: u32,
        value: i32,
        record: &mut [u8],
        store: &Store,
    ) -> Result<(), String> {
        let row = self
            .rows
            .get(&number)
            .ok_or_else(|| format!("setting {number} is not ours"))?;
        if !row.doc.options.iter().any(|o| o.value == value) {
            return Err(format!("{}: {value} is not one of its options", row.doc.key));
        }
        match &row.source {
            Source::Ext(field) => {
                let mut e = Ext::in_effect(&ext_of(record)?);
                field.set(&mut e, value)?;
                record[ext::AT..ext::AT + ext::LEN].copy_from_slice(&e.encode());
                Ok(())
            }
            Source::Store(key) => {
                let def = store.def(key).ok_or_else(|| format!("no setting {key:?}"))?;
                let v = match def.kind {
                    DefKind::Bool => match value {
                        0 | 1 => Value::Bool(value == 1),
                        _ => return Err(format!("{key}: 0 or 1")),
                    },
                    _ => Value::Int(value.into()),
                };
                store.set(key, v).map(|_| ()).map_err(|e| e.to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests;
