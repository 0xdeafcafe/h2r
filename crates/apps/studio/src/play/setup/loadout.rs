//! The loadout Play and Playtest start with: a primary and secondary weapon
//! and starting grenades, written into the launch's scratch `.h2variant`
//! text. The values are the game variant record's own (settings 89, 94 and
//! 88), with the names a rules script writes for them (`rules::settings`),
//! so the game applies them as it applies any variant.

use serde_json::Value;
use variants::record;
use variants::{GameType, GameVariant, SettingId, ext, portable};

/// The player's picks. `None` keeps the game mode's own value for the slot.
/// The strings are the ids [`choices`] lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loadout {
    pub primary: Option<String>,
    pub secondary: Option<String>,
    pub grenades: Option<String>,
}

/// A slot's script setting name and record setting.
fn slot(field: &str) -> Option<(&'static str, SettingId)> {
    match field {
        "primary" => Some(("starting_weapon", SettingId(89))),
        "secondary" => Some(("secondary_weapon", SettingId(94))),
        "grenades" => Some(("starting_grenades", SettingId(88))),
        _ => None,
    }
}

/// Each value of a slot: stable id, the name to show and the record value.
fn values(field: &str) -> Vec<(&'static str, &'static str, i32)> {
    let Some((name, _)) = slot(field) else {
        return Vec::new();
    };
    if field == "grenades" {
        return vec![("on", "On", 1), ("off", "Off", 0)];
    }
    rules::settings::named(name)
        .map(|(_, row)| {
            row.kind
                .names()
                .iter()
                .map(|n| (n.name, n.label, n.value))
                .collect()
        })
        .unwrap_or_default()
}

/// The `(id, display name)` choices of `primary`, `secondary` or
/// `grenades`, empty for any other field. "Keep the mode's value" is
/// `None` in [`Loadout`], not one of these.
pub fn choices(field: &str) -> Vec<(String, String)> {
    values(field)
        .into_iter()
        .map(|(id, label, _)| (id.to_owned(), label.to_owned()))
        .collect()
}

impl Loadout {
    /// The picked slots as `(field, record setting, value)`; an id that is
    /// not one of the slot's [`choices`] is an error.
    fn picks(&self) -> Result<Vec<(&'static str, SettingId, i32)>, String> {
        [
            ("primary", &self.primary),
            ("secondary", &self.secondary),
            ("grenades", &self.grenades),
        ]
        .into_iter()
        .filter_map(|(field, id)| id.as_deref().map(|id| (field, id)))
        .map(|(field, id)| {
            let (_, setting) = slot(field).ok_or_else(|| format!("no loadout slot {field}"))?;
            let (.., value) = values(field)
                .into_iter()
                .find(|v| v.0 == id)
                .ok_or_else(|| format!("unknown {field} choice {id}"))?;
            Ok((field, setting, value))
        })
        .collect()
    }
}

/// `variant` (a `.h2variant`'s text) with `value`'s picks in its record.
/// A default `value` returns `variant` as given. With no variant, the picks
/// go on a stock Slayer record, the type the game builds for a multiplayer
/// boot with none (`boot::level_boot`). Only the file's record changes,
/// so its script, name and other fields stay. Multiplayer levels only:
/// level boot refuses a variant on any other.
pub fn apply(value: &Loadout, variant: Option<&str>) -> Result<Option<String>, String> {
    let picks = value.picks()?;
    if picks.is_empty() {
        return Ok(variant.map(str::to_owned));
    }
    let text = match variant {
        Some(text) => text.to_owned(),
        None => portable::export(
            &GameVariant::stock(GameType::Slayer).ok_or("no stock Slayer variant")?,
        ),
    };
    let bundle = portable::read(&text).map_err(|e| e.to_string())?;
    let mut v = bundle.variant().map_err(|e| e.to_string())?;
    let before = *v.bytes();
    for (field, setting, value) in picks {
        v.set(setting, value).map_err(|e| e.to_string())?;
        // One of our weapon ids in the extension block wins over the
        // record's byte, so the slot picked here drops it.
        if let ext::Block::Ext(mut e) = v.ext_state() {
            match field {
                "primary" => e.primary = 0,
                "secondary" => e.secondary = 0,
                _ => continue,
            }
            v.set_ext(&e).map_err(|e| e.to_string())?;
        }
    }
    if let Some(problem) = record::refused(&v).first() {
        return Err(format!("the game variant is invalid: {}", problem.what));
    }
    if *v.bytes() == before {
        return Ok(Some(text));
    }
    let mut file: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let version = file["version"]
        .as_u64()
        .ok_or("the game variant has no version")?;
    let key = if version <= u64::from(portable::VERSION_1) {
        "record"
    } else {
        "record_hex"
    };
    file[key] = v
        .bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
        .into();
    let out = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())? + "\n";
    portable::read(&out).map_err(|e| e.to_string())?;
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::rules_edit;

    fn pick(primary: Option<&str>, secondary: Option<&str>, grenades: Option<&str>) -> Loadout {
        Loadout {
            primary: primary.map(str::to_owned),
            secondary: secondary.map(str::to_owned),
            grenades: grenades.map(str::to_owned),
        }
    }

    fn record_of(text: &str) -> GameVariant {
        portable::import(text).unwrap().0
    }

    #[test]
    fn an_empty_loadout_changes_nothing() {
        assert_eq!(apply(&Loadout::default(), None), Ok(None));
        let text = portable::export(&GameVariant::stock(GameType::Oddball).unwrap());
        assert_eq!(
            apply(&Loadout::default(), Some(&text)),
            Ok(Some(text.clone()))
        );
    }

    #[test]
    fn no_variant_starts_from_slayer_and_keeps_the_other_slots() {
        let stock = GameVariant::stock(GameType::Slayer).unwrap();
        let out = apply(&pick(Some("shotgun"), None, Some("off")), None)
            .unwrap()
            .unwrap();
        let v = record_of(&out);
        assert_eq!(v.game_type(), GameType::Slayer);
        assert_eq!(v.get(SettingId(89)), Some(9));
        assert_eq!(v.get(SettingId(94)), stock.get(SettingId(94)));
        assert_eq!(v.get(SettingId(88)), Some(0));
    }

    #[test]
    fn every_listed_choice_is_one_the_game_keeps() {
        for field in ["primary", "secondary", "grenades"] {
            let list = choices(field);
            assert!(!list.is_empty(), "{field}");
            for (id, _) in list {
                let mut l = Loadout::default();
                match field {
                    "primary" => l.primary = Some(id),
                    "secondary" => l.secondary = Some(id),
                    _ => l.grenades = Some(id),
                }
                let out = apply(&l, None).unwrap().unwrap();
                assert!(portable::import(&out).unwrap().1.is_empty(), "{l:?}");
            }
        }
        assert!(choices("armor").is_empty());
    }

    #[test]
    fn a_scripts_variant_keeps_its_script_and_file_fields() {
        let (_, text) = rules_edit::game_variant_file(rules_edit::BLANK).unwrap();
        let mut file: Value = serde_json::from_str(&text).unwrap();
        file["description"] = "Kept".into();
        file["note"] = "also kept".into();
        let text = file.to_string();

        let out = apply(&pick(Some("magnum"), Some("none"), None), Some(&text))
            .unwrap()
            .unwrap();
        let after: Value = serde_json::from_str(&out).unwrap();
        for key in ["name", "description", "note", "script", "engine", "version"] {
            assert_eq!(after[key], file[key], "{key}");
        }
        let (old, new) = (record_of(&text), record_of(&out));
        assert_eq!(new.get(SettingId(89)), Some(4));
        assert_eq!(new.get(SettingId(94)), Some(1));
        assert_eq!(new.ext(), old.ext());
        assert!(portable::read(&out).unwrap().check().is_ok());
    }

    #[test]
    fn a_picked_slot_drops_our_weapon_id_for_that_slot_only() {
        let mut v = GameVariant::stock(GameType::Slayer).unwrap();
        let id = variants::ext_weapons::id_at(1);
        let e = ext::Ext {
            primary: id,
            secondary: id,
            gravity: 50,
            ..ext::Ext::default()
        };
        v.set_ext(&e).unwrap();
        let out = apply(&pick(Some("smg"), None, None), Some(&portable::export(&v)))
            .unwrap()
            .unwrap();
        assert_eq!(record_of(&out).ext(), ext::Ext { primary: 0, ..e });
    }

    #[test]
    fn unknown_picks_and_unreadable_variants_are_refused() {
        assert!(apply(&pick(Some("laser"), None, None), None).is_err());
        assert!(apply(&pick(None, None, Some("yes")), None).is_err());
        assert!(apply(&pick(Some("smg"), None, None), Some("")).is_err());
        assert!(apply(&pick(Some("smg"), None, None), Some("{}")).is_err());
    }
}
