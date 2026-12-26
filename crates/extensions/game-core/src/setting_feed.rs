//! The setting feed: what answers the retail editor's setter and getter
//! for the setting numbers of ours (docs/extensions/game/adding-ui.md, "Add a
//! setting row", "Feed a value from Rust").
//!
//! A page file of `content/ui/settings/` (`ui_kit::inject::settings`) gives
//! each setting a number past the record's own and a `feed` naming where
//! its value lives:
//!
//! | Feed | The value | Who else reads it |
//! |---|---|---|
//! | `ext.<field>` | a field of the record's extension block ([`variants::ext`], `+0x10c`) | the sim, Studio, `variants.get` |
//! | `record.<n>` | retail setting `n` of the record itself (`variants::record::field`), for a setting retail has no row for (the team count, 93) | the record's own reader |
//! | `store.<key>` | a [`settings::Store`] setting | `h2 settings get/set`, the settings file |
//! | `list.<source>.<slot>` | slot `<slot>` of a [`lists::ListSource`], the rows a list data point has for the record | the lists' own readers |
//!
//! [`Feed::get`] and [`Feed::set`] are the whole feed: they read and write
//! the record bytes or the store, so the page, `h2 settings` and the record
//! agree because there is one copy of each value. A retail setting number
//! is never ours ([`Feed::owns`] is false for it), so the setter and getter
//! hooks answer ours and leave the rest to the retail code.
//!
//! The guest hooks on the setter (`0x2373be`) and the getter (`0x2374f0`)
//! that call these two functions are in [`guest`].

use std::collections::BTreeMap;
use std::sync::Arc;

use settings::{Kind as DefKind, Store, Value};
use variants::ext::{self, Ext};
use variants::record::{GameVariant, RECORD_SIZE, SettingId};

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
    /// Our weapon id for the starting weapon (`ext_weapons`).
    Primary,
    Secondary,
    /// The match's hour, 0 the map's own light (`crate::match_sun`).
    TimeOfDay,
    /// Whether the sun moves.
    DayNight,
    /// The minutes a whole day takes, 0 the map's own.
    DayLength,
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
            "primary" => Self::Primary,
            "secondary" => Self::Secondary,
            "time_of_day" => Self::TimeOfDay,
            "day_night" => Self::DayNight,
            "day_length" => Self::DayLength,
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
            Self::Primary => e.primary.into(),
            Self::Secondary => e.secondary.into(),
            Self::TimeOfDay => e.time_of_day.into(),
            Self::DayNight => e.day_night.into(),
            Self::DayLength => e.day_length.into(),
        }
    }

    /// Sets the field, refusing a value the block cannot hold
    /// ([`Ext::out_of_range`]).
    pub fn set(self, e: &mut Ext, v: i32) -> Result<(), String> {
        let word = |v: i32| u16::try_from(v).map_err(|_| format!("{v} does not fit a percent"));
        let byte = |v: i32, what: &str| u8::try_from(v).map_err(|_| format!("{v} does not fit {what}"));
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
            Self::Primary => next.primary = word(v)?,
            Self::Secondary => next.secondary = word(v)?,
            Self::TeamSize => next.team_size = byte(v, "a team size")?,
            Self::TimeOfDay => next.time_of_day = byte(v, "an hour")?,
            Self::DayLength => next.day_length = byte(v, "a day's minutes")?,
            Self::DayNight => match v {
                0 | 1 => next.day_night = v == 1,
                _ => return Err(format!("{v}: 0 or 1")),
            },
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
    /// A retail setting of the record, by its number.
    Record(u32),
    /// Slot `slot` of the list `source` ([`lists`]).
    List { source: String, slot: usize },
}

impl Source {
    /// The source a `feed:` names (`ext.gravity`, `store.graphics.fov`).
    pub fn parse(feed: &str) -> Result<Self, String> {
        if let Some(field) = feed.strip_prefix("ext.") {
            return Field::parse(field)
                .map(Self::Ext)
                .ok_or_else(|| format!("feed {feed:?}: no extension field {field:?}"));
        }
        if let Some(n) = feed.strip_prefix("record.") {
            return n
                .parse()
                .map(Self::Record)
                .map_err(|_| format!("feed {feed:?}: record.<setting number>"));
        }
        if let Some(rest) = feed.strip_prefix("list.") {
            return rest
                .rsplit_once('.')
                .and_then(|(source, slot)| {
                    Some(Self::List {
                        source: source.to_owned(),
                        slot: slot.parse().ok()?,
                    })
                })
                .filter(|s| matches!(s, Self::List { source, .. } if !source.is_empty()))
                .ok_or_else(|| format!("feed {feed:?}: list.<source>.<slot>"));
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
    lists: Vec<Arc<dyn lists::ListSource>>,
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
            for s in &d.rows() {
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
        Ok(Self {
            rows,
            lists: Vec::new(),
        })
    }

    /// The feed with list `source` answered by `list`.
    pub fn with_list(mut self, list: Arc<dyn lists::ListSource>) -> Self {
        self.lists.push(list);
        self
    }

    fn list(&self, source: &str) -> Option<&Arc<dyn lists::ListSource>> {
        self.lists.iter().find(|l| l.name() == source)
    }

    /// The rows list `source` has for `record`: what the page shows in its
    /// slots, in slot order. Empty for a list nobody answers.
    pub fn list_rows(&self, source: &str, record: &[u8]) -> Vec<lists::ListRow> {
        self.list(source).map(|l| l.rows(record)).unwrap_or_default()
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
            Source::Record(n) => GameVariant::from_bytes(record).ok()?.get(SettingId(*n)),
            Source::List { source, slot } => {
                Some(self.list(source)?.rows(record).get(*slot)?.index)
            }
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
            Source::Record(n) => {
                let mut v = GameVariant::from_bytes(record).map_err(|e| e.to_string())?;
                v.set(SettingId(*n), value).map_err(|e| e.to_string())?;
                record.copy_from_slice(&v.to_bytes());
                Ok(())
            }
            Source::List { source, slot } => self
                .list(source)
                .ok_or_else(|| format!("no list {source:?} is answered"))?
                .set(record, *slot, value),
        }
    }
}

pub mod guest;
pub mod lists;

#[cfg(test)]
mod tests;
