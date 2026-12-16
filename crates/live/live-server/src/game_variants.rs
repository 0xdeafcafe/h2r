//! Game variants in words and the scripts they name
//! (docs/live/live-server/api/live-api-rules.md "Game types",
//! docs/formats/rules/rules-engine.md "Workbench").
//!
//! A game variant is a preset of a published game type, whose file Live
//! derives on read (`rule_scripts`); there is no store of variants. This
//! module holds what the game type routes and the hopper gate share: a
//! record's settings in words, a script's options, settings and Quick
//! Options marks for the workbench's check, the built-in scripts by hash,
//! the script policy of a saved or built-in script, and the download
//! header of a `.h2variant`.

use std::collections::HashMap;
use std::sync::OnceLock;

use axum::http::HeaderValue;
use live_proto::rules::Setting;
use live_proto::ErrorCode;
use serde::Serialize;
use variants::portable;
use variants::record::{self, GameVariant, Kind};

use crate::app::{ApiError, Live, forbidden, invalid};

type ApiResult<T> = Result<T, ApiError>;

// ---------- views ----------

/// The record's settings in words: every setting of its game type we have
/// a name for (`record::symbolic_name`), on/off for the flags, then the
/// extension options in one line.
pub fn settings(v: &GameVariant) -> Vec<Setting> {
    let mut out = Vec::new();
    for (id, value) in v.known_settings() {
        let Some(label) = record::symbolic_name(id) else {
            continue;
        };
        let value = match record::field(id).map(|f| f.kind) {
            Some(Kind::Bit16(_) | Kind::Bit32(_) | Kind::Bool8) => {
                if value != 0 { "On" } else { "Off" }.to_string()
            }
            _ => value.to_string(),
        };
        out.push(Setting {
            label: label.to_string(),
            value,
        });
    }
    let e = v.ext();
    if !e.is_default() {
        out.push(Setting {
            label: "Extras".into(),
            value: e.summary(),
        });
    }
    out
}

/// One option a script declares, for the workbench's variant form.
#[derive(Debug, Serialize)]
pub struct OptionView {
    pub name: String,
    pub label: String,
    pub description: Option<String>,
    /// `int`, `bool` or `enum`.
    pub kind: &'static str,
    pub lo: i32,
    pub hi: i32,
    pub default: i32,
    /// An enum's value names, by value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
}

fn string(ir: &rules::Ir, i: u16) -> String {
    ir.strings.get(usize::from(i)).cloned().unwrap_or_default()
}

/// The options a script declares, in declaration order.
pub fn option_views(ir: &rules::Ir) -> Vec<OptionView> {
    ir.options
        .iter()
        .map(|o| {
            let (kind, values) = match o.ty {
                rules::Ty::Bool => ("bool", None),
                rules::Ty::Enum(e) => (
                    "enum",
                    Some(
                        ir.enums
                            .get(usize::from(e))
                            .map(|d| d.variants.iter().map(|&s| string(ir, s)).collect())
                            .unwrap_or_default(),
                    ),
                ),
                _ => ("int", None),
            };
            OptionView {
                name: string(ir, o.name),
                label: string(ir, o.label),
                description: o.description.map(|d| string(ir, d)),
                kind,
                lo: o.lo,
                hi: o.hi,
                default: o.default,
                values,
            }
        })
        .collect()
}

/// A script's `settings` block row, in words: the table's name and label
/// and the value's text (`rules::settings::value_label`).
#[derive(Debug, Serialize)]
pub struct ScriptSetting {
    pub name: String,
    pub label: String,
    pub value: String,
}

/// One Quick Options mark: a record setting of the table (`setting`) or
/// one of the script's options (`option`).
#[derive(Debug, Serialize)]
pub struct QuickView {
    pub kind: &'static str,
    pub name: String,
    pub label: String,
}

/// The settings block, in the blob's (table) order. A row this build's
/// table lacks is left out.
pub fn script_settings(ir: &rules::Ir) -> Vec<ScriptSetting> {
    ir.settings
        .iter()
        .filter_map(|s| {
            let row = rules::settings::row_at(s.index)?;
            Some(ScriptSetting {
                name: row.name.to_string(),
                label: row.label.to_string(),
                value: rules::settings::value_label(s.index, s.value),
            })
        })
        .collect()
}

/// The Quick Options marks, in the script's order.
pub fn quick_views(ir: &rules::Ir) -> Vec<QuickView> {
    ir.quick
        .iter()
        .filter_map(|q| match *q {
            rules::ir::Quick::Setting(i) => {
                let row = rules::settings::row_at(i)?;
                Some(QuickView {
                    kind: "setting",
                    name: row.name.to_string(),
                    label: row.label.to_string(),
                })
            }
            rules::ir::Quick::Option(i) => {
                let o = ir.options.get(usize::from(i))?;
                Some(QuickView {
                    kind: "option",
                    name: string(ir, o.name),
                    label: string(ir, o.label),
                })
            }
        })
        .collect()
}

/// Who scores the game, as the view names it: `carrier` when the script
/// `uses` an engine's scoring, else `script`.
pub fn scoring_word(ir: &rules::Ir) -> &'static str {
    if ir.header.uses.is_some() { "carrier" } else { "script" }
}


/// Every built-in, example and default-lineup script by IR hash, compiled
/// once. The default lineup's (`rules::builtin::MATCHMAKING`) are the
/// scripts the built-in hopper entries name.
pub(crate) fn builtins() -> &'static HashMap<String, &'static str> {
    static ALL: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
    ALL.get_or_init(|| {
        rules::builtin::ALL
            .iter()
            .map(|b| b.source)
            .chain(rules::builtin::MATCHMAKING.iter().map(|m| m.source))
            .chain(rules::builtin::examples().iter().map(|(_, s)| *s))
            .filter_map(|src| Some((rules::compile(src).ok()?.id().to_string(), src)))
            .collect()
    })
}

impl Live {
    /// The script policy (`rules::policy`) for the saved or built-in
    /// script with this full hash in `context`: its first refused
    /// capability, by name and reason.
    fn script_policy(&self, hash: &str, context: rules::policy::Context<'_>) -> ApiResult<()> {
        let ir = self.script_ir(hash)?;
        match rules::policy::check(context, &ir.header.requires, ir.header.api_version)
            .into_iter()
            .next()
        {
            Some(d) => Err(forbidden(format!("the rules script {hash}: {d}"))),
            None => Ok(()),
        }
    }

    /// A session's script against the policy of its kind of game: a
    /// ranked session's `rules` names a script Live knows whose header the
    /// ranked policy takes. Custom and hopper sessions are checked at the
    /// host and at the hopper's edit.
    pub(crate) fn check_session_rules(&self, flags: &str, script: Option<&str>) -> ApiResult<()> {
        match script {
            Some(hash) if flags == "ranked" => {
                self.script_policy(hash, rules::policy::Context::Ranked)
            }
            _ => Ok(()),
        }
    }

    /// A hopper slot's script as its verified IR, for the hopper gate
    /// (`admin::check_pairs`).
    pub(crate) fn slot_script_ir(&self, prefix: &str) -> ApiResult<rules::ir::Ir> {
        self.script_ir(&self.slot_script_hash(prefix)?)
    }

    /// A hopper slot's script, named by the record's hash prefix (16
    /// lowercase hex digits), against `context`: one saved or built-in
    /// script has the prefix, and the context takes its header.
    pub(crate) fn check_slot_script(
        &self,
        prefix: &str,
        context: rules::policy::Context<'_>,
    ) -> ApiResult<()> {
        self.script_policy(&self.slot_script_hash(prefix)?, context)
    }

    /// The hash of the one saved or built-in script a hopper record's hash
    /// prefix (16 lowercase hex digits) names.
    pub(crate) fn slot_script_hash(&self, prefix: &str) -> ApiResult<String> {
        let mut hashes: Vec<String> = builtins()
            .keys()
            .filter(|h| h.starts_with(prefix))
            .cloned()
            .collect();
        hashes.extend(self.rules.read().hashes_with_prefix(prefix));
        hashes.sort();
        hashes.dedup();
        match hashes.as_slice() {
            [] => Err(invalid(format!(
                "no saved or built-in script has hash prefix {prefix}"
            ))),
            [hash] => Ok(hash.clone()),
            _ => Err(invalid(format!(
                "more than one script has hash prefix {prefix}"
            ))),
        }
    }

    /// A published game type's or a built-in's IR, verified, by IR hash.
    fn script_ir(&self, hash: &str) -> ApiResult<rules::ir::Ir> {
        if !live_proto::rules::valid_hash(hash) {
            return Err(invalid("script_hash is 64 lowercase hex digits"));
        }
        let (source, modules, _) = self
            .game_type_source(hash)
            .ok_or_else(|| invalid("no published game type or built-in script has this hash"))?;
        let read = |name: &str| modules.get(name).cloned();
        let ir = rules::lang::compile_files(crate::rule_scripts::ROOT, &source, &read)
            .map_err(|e| ApiError::new(ErrorCode::Unavailable, format!("the saved source: {e}")))?;
        if ir.id().to_string() != hash {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "this build compiles the saved source to another blob",
            ));
        }
        rules::verify::load(&ir.encode())
            .map(|(ir, _)| ir)
            .map_err(|e| invalid(format!("the script does not load: {e}")))
    }
}

/// `attachment` with an ASCII file name and the UTF-8 one (RFC 6266).
pub(crate) fn disposition(name: &str) -> HeaderValue {
    let file = portable::file_name(name);
    let ascii: String = file
        .chars()
        .map(|c| if (c.is_ascii_graphic() && c != '"' && c != '\\') || c == ' ' { c } else { '_' })
        .collect();
    let utf8 = percent_encoding::utf8_percent_encode(&file, percent_encoding::NON_ALPHANUMERIC);
    HeaderValue::from_str(&format!(
        "attachment; filename=\"{ascii}\"; filename*=UTF-8''{utf8}"
    ))
    .unwrap_or_else(|_| HeaderValue::from_static("attachment; filename=\"variant.h2variant\""))
}


#[cfg(test)]
mod tests {
    use super::*;
    use variants::record::GameType;

    /// The server's port of the game's defaults writer and the editor's
    /// agree on every type: the same 0x130 bytes. Slice 2 left the stock
    /// record named by our type label with description number 0xff.
    #[test]
    fn stock_agrees_with_the_hopper_stock_record() {
        use live_proto::hopper::variant::{GameType as HopperType, VariantRecord};
        for t in HopperType::ALL {
            let ours = GameType::from_engine(t.engine() as i32);
            let label = ours.label();
            let hopper = VariantRecord::stock(t, &label);
            let editor = GameVariant::stock(ours).expect("the editor offers this type");
            assert_eq!(editor.bytes()[..], hopper.bytes()[..], "{label}");
        }
    }

    /// A settings script that scores through Slayer, with quick marks.
    const DUEL: &str = "rules \"Duel\" 1\ntype slayer\nuses slayer\nquick score_limit, time_limit, starting_weapon\n\nsettings {\n    starting_weapon = magnum\n    score_limit = 15\n}\n";

    #[test]
    fn the_script_view_words_settings_and_quick() {
        let duel = rules::compile(DUEL).unwrap();
        assert_eq!(scoring_word(&duel), "carrier");
        let settings = script_settings(&duel);
        assert_eq!(settings.iter().find(|s| s.name == "score_limit").unwrap().value, "15");
        let quick = quick_views(&duel);
        assert_eq!(quick.len(), duel.quick.len());
        assert_eq!((quick[0].kind, quick[0].name.as_str()), ("setting", "score_limit"));
        let slayer = rules::compile(rules::builtin::SLAYER).unwrap();
        assert_eq!(scoring_word(&slayer), "script");
        assert!(script_settings(&slayer).is_empty());
    }
}
