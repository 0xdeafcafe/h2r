//! A game type's presets as game variants, and game variants as presets
//! (docs/formats/rules/rules-presets.md). A game type is one `.rules`
//! file; each `preset` block of it is a variant. The record of a preset
//! is [`record_for_preset`]: the script's own record
//! ([`portable::record_for`]) with the preset's settings laid over the
//! script's, its record settings by number, its name and its options. A
//! `.h2variant` is what a playlist, Live and the game's store take, made by
//! [`from_preset`]; the import of one (a Halo 2 variant, an old file) is
//! [`preset_of`], the preset that makes the same record, and
//! [`import`], the game type file that holds it.

use rules::preset::{self, Preset, Raw};

use crate::ext::{self, Block, Mode};
use crate::portable::{self, Attach, Bundle, PortableError};
use crate::record::{self, GameType, GameVariant, SettingId};

/// The record of `p`, a preset of `ir`: the stock record of the script's
/// settings with the preset's laid over them ([`portable::settings_record`]),
/// its `setting_<n>` values, its name, and the reference to the script
/// (mode 2, the script's hash prefix, the option bits of the preset's
/// options over the defaults). A preset names the same script as the
/// script's own variant: presets are not in the IR. Refused as
/// [`portable::record_for`] refuses, and for a record setting the record's
/// clean-up rejects.
pub fn record_for_preset(ir: &rules::Ir, p: &Preset) -> Result<GameVariant, PortableError> {
    let mut merged = ir.clone();
    merged.settings = p.settings_over(&ir.settings);
    let mut v = portable::settings_record(&merged)?;
    for r in &p.raw {
        v.set(SettingId(r.setting), r.value)
            .map_err(|e| PortableError::Setting(format!("setting_{}: {e}", r.setting)))?;
    }
    if let Some(problem) = record::refused(&v).into_iter().next() {
        return Err(PortableError::Refused(problem.what));
    }
    portable::check_name(&p.name)?;
    v.set_name(&p.name).map_err(|e| PortableError::Edit(e.to_string()))?;
    let bits = ir.pack_options(&p.options).map_err(|e| PortableError::Options(e.to_string()))?;
    let mut e = v.ext();
    e.script = ext::Script { mode: Mode::Rules, prefix: ir.id().0[..8].try_into().unwrap(), options: bits };
    v.set_ext(&e).map_err(|e| PortableError::Edit(e.to_string()))?;
    Ok(v)
}

/// The `.h2variant` of `p`: its record, its name, its about (else the
/// script's), and the script with `source` when it is to travel. What a
/// playlist entry and Live's derived variant are: a game type and a
/// preset's name.
pub fn from_preset(ir: &rules::Ir, source: Option<&str>, p: &Preset) -> Result<Bundle, PortableError> {
    let v = record_for_preset(ir, p)?;
    let attach = Attach { ir: ir.encode(), source: source.map(str::to_string), options: Some(v.ext().script.options) };
    let about = p.about.as_deref().unwrap_or(&ir.header.about);
    Bundle::of_preset(&v, &p.name, about, attach)
}

/// A built-in entry's variant: a script's own, or a preset of a game type
/// (`rules::builtin::Script::preset`, `Matchmaking::preset`).
#[derive(Clone, Debug)]
pub struct Entry {
    pub ir: rules::Ir,
    /// The variant's name: the preset's, else the script's.
    pub name: String,
    /// Its description: the preset's `about`, else the script's.
    pub about: String,
    pub record: GameVariant,
}

/// The variant of `source`, or of its preset named `preset`: the record
/// [`record_for_preset`] makes of the preset, else the script's own
/// ([`portable::record_for`], default options). Why there is none, as text.
pub fn entry(source: &str, preset: Option<&str>) -> Result<Entry, String> {
    let ir = rules::compile(source).map_err(|e| format!("its script does not compile: {e}"))?;
    let Some(name) = preset else {
        let record = portable::record_for(&ir, &[]).map_err(|e| format!("its script makes no record: {e}"))?;
        return Ok(Entry { name: ir.header.name.clone(), about: ir.header.about.clone(), ir, record });
    };
    let presets = rules::lang::diagnose(source).presets;
    let p = presets
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| format!("{} has no preset {name:?}", ir.header.name))?;
    let record = record_for_preset(&ir, p).map_err(|e| format!("its preset {name:?} makes no record: {e}"))?;
    let about = p.about.clone().unwrap_or_else(|| ir.header.about.clone());
    Ok(Entry { name: p.name.clone(), about, ir, record })
}

/// What [`preset_of`] could not carry: each setting whose value the
/// preset's record does not match, by our name for it.
pub type Lost = Vec<String>;

/// The preset of `ir` that makes `v`'s record, named `name`: every table
/// row whose value differs from the script's own record, every other
/// record setting that differs by number, and, when `v` names this script,
/// every option off its default. `about` is the variant's description.
/// Returns the settings the preset's record still differs in (a value out
/// of every row's range, a record on another index): an import says so
/// rather than dropping them unseen.
pub fn preset_of(ir: &rules::Ir, v: &GameVariant, name: &str, about: Option<&str>) -> Result<(Preset, Lost), PortableError> {
    let carrier = ir.header.engine();
    let base = portable::record_for(ir, &[])?;
    let mut p = Preset::named(name);
    p.about = about.filter(|a| !a.is_empty() && *a != ir.header.about).map(str::to_string);
    let mut stored: Vec<u32> = Vec::new();
    for (index, row) in rules::settings::TABLE.iter().enumerate() {
        if !row.applies(carrier) {
            continue;
        }
        if let Some(id) = row.setting(carrier) {
            stored.push(id);
        }
        let (Some(have), Some(was)) =
            (portable::setting_value(v, row, carrier), portable::setting_value(&base, row, carrier))
        else {
            continue;
        };
        if have != was && row.in_range(have) {
            p.settings.push(rules::ir::Setting { index: index as u16, value: have });
        }
    }
    // Settings that share a field (the score settings 1 to 9, a type
    // area's bits) are one value: the first number names it, and a field a
    // row stores is the row's.
    let mut fields: Vec<record::Field> = stored.iter().filter_map(|id| record::field(SettingId(*id))).collect();
    for id in record::all_settings() {
        let Some(field) = record::field(id) else { continue };
        if fields.contains(&field) || id.0 >= preset::SETTING_LIMIT {
            continue;
        }
        // The type area belongs to one type: a setting of another type is
        // not this record's.
        if record::fallback_owner(id).is_some_and(|t| t != v.game_type()) {
            continue;
        }
        fields.push(field);
        if let (Some(have), Some(was)) = (v.get(id), base.get(id))
            && have != was
        {
            p.raw.push(Raw { setting: id.0, value: have });
        }
    }
    if let Block::Ext(e) = v.ext_state()
        && e.script.mode == Mode::Rules
        && e.script.prefix == ir.id().0[..8]
    {
        for index in 0..ir.options.len() {
            let name = ir.option_name(index);
            let (Some(have), Some(was)) =
                (ir.option_value(e.script.options, name), ir.option_value(ir.default_options(), name))
            else {
                continue;
            };
            if have != was {
                p.options.push((name.to_string(), rules::ir::OptionValue::Int(i64::from(have))));
            }
        }
    }
    let made = match record_for_preset(ir, &p) {
        Ok(made) => made,
        // A value the record refuses on its own goes, named, and the rest
        // is tried again.
        Err(_) if !p.raw.is_empty() => {
            let raw = std::mem::take(&mut p.raw);
            let lost = raw.iter().map(|r| setting_label(r.setting)).collect();
            record_for_preset(ir, &p)?;
            return Ok((p, lost));
        }
        Err(e) => return Err(e),
    };
    let lost = record::all_settings()
        .filter(|id| record::fallback_owner(*id).is_none_or(|t| t == v.game_type()))
        .filter(|id| v.get(*id) != made.get(*id))
        .map(|id| setting_label(id.0))
        .collect();
    Ok((p, lost))
}

fn setting_label(id: u32) -> String {
    match record::symbolic_name(SettingId(id)) {
        Some(n) => format!("{n} (setting {id})"),
        None => format!("setting {id}"),
    }
}

/// The game type file a variant of a built-in type with no script goes
/// to: `uses` that type's built-in game, named and filed as the type.
pub fn builtin_source(ty: GameType) -> Option<String> {
    let word = word_of(ty)?;
    Some(format!("rules \"{}\" 1\ntype {word}\nuses {word}\n", ty.label()))
}

/// The rules language's word for a retail game type.
pub fn word_of(ty: GameType) -> Option<&'static str> {
    Some(match ty {
        GameType::Ctf => "ctf",
        GameType::Slayer => "slayer",
        GameType::Oddball => "oddball",
        GameType::King => "koth",
        GameType::Juggernaut => "juggernaut",
        GameType::Territories => "territories",
        GameType::Assault => "assault",
        _ => return None,
    })
}

/// One `.h2variant` (or record) made a preset of its game type: the game
/// type file's text with the preset added, the preset's name, and what it
/// could not carry.
#[derive(Clone, Debug, PartialEq)]
pub struct Imported {
    /// The game type's source with the preset in it.
    pub source: String,
    /// The script's `rules "<name>"`: the game type the preset joined.
    pub game_type: String,
    pub preset: String,
    pub lost: Lost,
}

/// Why a variant did not import.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ImportError {
    #[error("{0}")]
    Portable(String),
    /// It names a script whose source is not at hand.
    #[error("it names a script whose source is not at hand (hash prefix {0})")]
    NoSource(String),
    #[error("its game type has no built-in game to use")]
    NoBuiltin,
    #[error("the game type's source does not compile: {0}")]
    Source(String),
}

impl From<PortableError> for ImportError {
    fn from(e: PortableError) -> Self {
        ImportError::Portable(e.to_string())
    }
}

/// Imports `v` (named `name`, described `about`) as a preset of its game
/// type: the script its record names (the bundle's own source when it
/// carries one, else `known`, which gives the source of a script by its
/// 8-byte hash prefix), or for a record that names none, the built-in
/// type's file ([`builtin_source`]). `existing` gives the current text of
/// a game type's file by its script's name, so presets join the file they
/// belong in; a preset whose name the file has already gets a free name
/// (`Pro 2`).
pub fn import(
    v: &GameVariant,
    name: &str,
    about: Option<&str>,
    carried: Option<&str>,
    known: &dyn Fn(&[u8; 8]) -> Option<String>,
    existing: &dyn Fn(&str) -> Option<String>,
) -> Result<Imported, ImportError> {
    let named = match v.ext_state() {
        Block::Ext(e) if e.script.mode == Mode::Rules => Some(e.script.prefix),
        _ => None,
    };
    let base = match named {
        Some(prefix) => match carried.map(str::to_string).or_else(|| known(&prefix)) {
            Some(src) => src,
            None => return Err(ImportError::NoSource(prefix.iter().map(|b| format!("{b:02x}")).collect())),
        },
        None => builtin_source(v.game_type()).ok_or(ImportError::NoBuiltin)?,
    };
    let compiled = rules::lang::diagnose(&base);
    let ir = compiled.ir.ok_or_else(|| {
        ImportError::Source(compiled.diagnostics.first().map_or_else(String::new, |d| d.message.clone()))
    })?;
    let title = ir.header.name.clone();
    let source = existing(&title).unwrap_or(base);
    let have = rules::lang::diagnose(&source);
    let ir = have.ir.unwrap_or(ir);
    let taken: Vec<String> = have.presets.iter().map(|p| p.name.to_lowercase()).collect();
    let free = free_name(name, &taken);
    let (p, lost) = preset_of(&ir, v, &free, about)?;
    let text = preset::render(&p, &ir);
    let source = preset::splice(&source, &free, Some(&text))
        .ok_or_else(|| ImportError::Source("the game type's file does not parse".into()))?;
    Ok(Imported { source, game_type: title, preset: free, lost })
}

/// `name`, or `name 2`, `name 3`... the first that `taken` (lowercased)
/// lacks, cut on a character to fit the name's cap: an import's preset,
/// and an editor's new or duplicated one.
pub fn free_name(name: &str, taken: &[String]) -> String {
    let name = if name.trim().is_empty() { "Imported" } else { name.trim() };
    if !taken.contains(&name.to_lowercase()) {
        return name.to_string();
    }
    for n in 2.. {
        let suffix = format!(" {n}");
        let room = preset::MAX_NAME_UNITS - suffix.len();
        let mut stem = String::new();
        for c in name.chars() {
            if stem.encode_utf16().count() + c.len_utf16() > room {
                break;
            }
            stem.push(c);
        }
        let candidate = format!("{}{suffix}", stem.trim_end());
        if !taken.contains(&candidate.to_lowercase()) {
            return candidate;
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SLAYER: &str = "rules \"Slayer\" 1\ntype slayer\nuses slayer\n\nsettings {\n    score_limit = 25\n}\n\npreset \"Pro\" {\n    about \"Fifty kills.\"\n    score_limit = 50\n    motion_sensor = false\n    gravity = 50\n}\n";

    fn compiled(src: &str) -> (rules::Ir, Vec<Preset>) {
        let c = rules::lang::diagnose(src);
        (c.ir.unwrap_or_else(|| panic!("{:?}", c.diagnostics)), c.presets)
    }

    fn row_value(v: &GameVariant, name: &str) -> i32 {
        let (_, row) = rules::settings::named(name).unwrap();
        portable::setting_value(v, row, v.game_type().engine() as u8).unwrap()
    }

    #[test]
    fn a_presets_record_lays_its_settings_over_the_scripts() {
        let (ir, presets) = compiled(SLAYER);
        let v = record_for_preset(&ir, &presets[0]).unwrap();
        assert_eq!(v.name(), "Pro");
        assert_eq!(row_value(&v, "score_limit"), 50);
        assert_eq!(row_value(&v, "motion_sensor"), 0);
        assert_eq!(v.ext().gravity, 50);
        // It names the same script as the script's own variant.
        let own = portable::record_for(&ir, &[]).unwrap();
        assert_eq!(v.ext().script.prefix, own.ext().script.prefix);
        assert_eq!(row_value(&own, "score_limit"), 25);
    }

    #[test]
    fn an_entry_is_its_presets_variant_or_the_scripts_own() {
        let (ir, presets) = compiled(SLAYER);
        let pro = entry(SLAYER, Some("Pro")).unwrap();
        assert_eq!((pro.name.as_str(), pro.about.as_str()), ("Pro", "Fifty kills."));
        assert_eq!(pro.record, record_for_preset(&ir, &presets[0]).unwrap());
        let own = entry(SLAYER, None).unwrap();
        assert_eq!(own.name, "Slayer");
        assert_eq!(own.record, portable::record_for(&ir, &[]).unwrap());
        assert_eq!(entry(SLAYER, Some("Team Pro")).unwrap_err(), "Slayer has no preset \"Team Pro\"");
    }

    #[test]
    fn a_presets_h2variant_keeps_its_extras_and_checks() {
        let (ir, presets) = compiled(SLAYER);
        let b = from_preset(&ir, Some(SLAYER), &presets[0]).unwrap();
        assert_eq!(b.name, "Pro");
        assert_eq!(b.description, "Fifty kills.");
        assert_eq!(b.variant().unwrap().ext().gravity, 50);
        b.check().unwrap();
        assert_eq!(b.script.as_ref().unwrap().source.as_deref(), Some(SLAYER));
    }

    #[test]
    fn preset_of_gives_back_the_preset_that_made_the_record() {
        let (ir, presets) = compiled(SLAYER);
        let v = record_for_preset(&ir, &presets[0]).unwrap();
        let (p, lost) = preset_of(&ir, &v, "Pro", Some("Fifty kills.")).unwrap();
        assert!(lost.is_empty(), "{lost:?}");
        assert_eq!(p, presets[0]);
    }

    #[test]
    fn a_retail_variant_with_no_script_imports_into_a_file_that_uses_the_builtin() {
        let mut v = GameVariant::stock(GameType::Slayer).unwrap();
        let (_, row) = rules::settings::named("score_limit").unwrap();
        v.set(SettingId(row.setting(GameType::Slayer.engine() as u8).unwrap()), 15).unwrap();
        let none = |_: &[u8; 8]| None;
        let fresh = |_: &str| None;
        let got = import(&v, "Quick Slayer", None, None, &none, &fresh).unwrap();
        assert_eq!(got.game_type, "Slayer");
        assert_eq!(got.preset, "Quick Slayer");
        let (ir, presets) = compiled(&got.source);
        assert!(got.source.starts_with("rules \"Slayer\" 1\ntype slayer\nuses slayer\n"), "{}", got.source);
        assert_eq!(ir.header.name, "Slayer");
        assert_eq!(presets.len(), 1);
        let made = record_for_preset(&ir, &presets[0]).unwrap();
        assert_eq!(row_value(&made, "score_limit"), 15);
        // A second one joins the same file under a free name.
        let first = got.source.clone();
        let again = import(&v, "Quick Slayer", None, None, &none, &|t: &str| (t == "Slayer").then(|| first.clone())).unwrap();
        assert_eq!(again.preset, "Quick Slayer 2");
        let (_, presets) = compiled(&again.source);
        assert_eq!(presets.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Quick Slayer", "Quick Slayer 2"]);
    }

    #[test]
    fn a_variant_naming_a_script_imports_into_that_scripts_file() {
        let src = "rules \"Count\" 1\ntype slayer\noption kill_points: int 1..5 = 1\non kill(victim, killer) {\n    if let k = killer {\n        score(k, kill_points)\n    }\n}\n";
        let (ir, _) = compiled(src);
        let mut made = portable::record_for(&ir, &[("kill_points".into(), rules::ir::OptionValue::Int(3))]).unwrap();
        made.set_name("Triple").unwrap();
        let known = |p: &[u8; 8]| (p == &ir.id().0[..8]).then(|| src.to_string());
        let got = import(&made, "Triple", None, None, &known, &|_| None).unwrap();
        assert!(got.source.ends_with("preset \"Triple\" {\n    kill_points = 3\n}\n"), "{}", got.source);
        assert!(got.lost.is_empty());
        // Without its source it does not import.
        let err = import(&made, "Triple", None, None, &|_| None, &|_| None).unwrap_err();
        assert!(matches!(err, ImportError::NoSource(_)));
    }

    #[test]
    fn free_names_count_up_within_the_cap() {
        assert_eq!(free_name("Pro", &[]), "Pro");
        assert_eq!(free_name("Pro", &["pro".into()]), "Pro 2");
        let long = "A".repeat(31);
        let got = free_name(&long, &[long.to_lowercase()]);
        assert_eq!(got.len(), 31);
        assert!(got.ends_with(" 2"));
    }
}
