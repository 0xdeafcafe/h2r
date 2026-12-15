//! A game type's presets: the named variants one `.rules` file holds
//! (docs/formats/rules/rules-presets.md). A preset is a `preset "Pro" { ... }`
//! block of the source: an `about` line and `name = value` lines over the
//! script's own `settings` block, each a row of [`crate::settings::TABLE`],
//! a `setting_<n>` of the record that no row names, or one of the script's
//! options.
//!
//! Presets are not in the IR: the blob, and so the script's hash, is the
//! same whatever presets the file holds, and a preset's variant names the
//! script by that hash (`variants::portable::record_for_preset`). The
//! compiler checks them ([`crate::lang::Compiled::presets`]); this module
//! holds what a preset is, the rules its name and about keep, and the
//! source edits an editor makes to one block ([`render`], [`splice`]).

use crate::ir::{Ir, OptionValue, Setting};
use crate::lang::Pos;
use crate::settings::{self, Kind};

/// The most presets one game type holds.
pub const MAX_PRESETS: usize = 32;
/// A preset's name, UTF-16 units: a game variant record's name
/// (`variants::record::MAX_NAME_UNITS`).
pub const MAX_NAME_UNITS: usize = 31;
/// A preset's about, UTF-16 units: a variant's description
/// (`variants::portable::MAX_DESCRIPTION_UNITS`).
pub const MAX_ABOUT_UNITS: usize = 150;
/// The record's setting numbers run below this (`variants::record::field`).
pub const SETTING_LIMIT: u32 = 0x70;

/// A record setting no table row names, by its number
/// (`setting_15 = 1`). The record's own check (`variants::record::check`)
/// holds its value to the record's range when the variant is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Raw {
    pub setting: u32,
    pub value: i32,
}

/// One checked preset.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub about: Option<String>,
    /// Table rows, by index ascending: laid over the script's `settings`.
    pub settings: Vec<Setting>,
    /// Record settings by number, ascending.
    pub raw: Vec<Raw>,
    /// The script's options it sets, each as its raw value (an enum's
    /// value index, a time's whole seconds), in the block's order.
    pub options: Vec<(String, OptionValue)>,
}

impl Preset {
    /// A preset of nothing: the script's own variant under `name`.
    pub fn named(name: &str) -> Preset {
        Preset { name: name.to_string(), about: None, settings: Vec::new(), raw: Vec::new(), options: Vec::new() }
    }

    /// How many values it sets.
    pub fn len(&self) -> usize {
        self.settings.len() + self.raw.len() + self.options.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The script's settings with this preset's laid over them, by index
    /// ascending.
    pub fn settings_over(&self, base: &[Setting]) -> Vec<Setting> {
        let mut out: Vec<Setting> = base.iter().filter(|s| !self.settings.iter().any(|p| p.index == s.index)).copied().collect();
        out.extend(self.settings.iter().copied());
        out.sort_by_key(|s| s.index);
        out
    }
}

/// `setting_12` is record setting 12; `None` for any other name.
pub fn raw_setting(name: &str) -> Option<u32> {
    let digits = name.strip_prefix("setting_")?;
    if digits.is_empty() || digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = digits.parse().ok()?;
    (n < SETTING_LIMIT && (digits == "0" || !digits.starts_with('0'))).then_some(n)
}

/// A preset's name: 1 to [`MAX_NAME_UNITS`] UTF-16 units, no space at an
/// end, and only what a variant's name may hold (`variants::portable::check_name`).
pub fn check_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        return Err("is empty");
    }
    if name.encode_utf16().count() > MAX_NAME_UNITS {
        return Err("is longer than 31 characters");
    }
    if name.starts_with(char::is_whitespace) || name.ends_with(char::is_whitespace) {
        return Err("starts or ends with a space");
    }
    text_chars(name)
}

/// A preset's about: at most [`MAX_ABOUT_UNITS`] UTF-16 units.
pub fn check_about(about: &str) -> Result<(), &'static str> {
    if about.encode_utf16().count() > MAX_ABOUT_UNITS {
        return Err("is longer than 150 characters");
    }
    text_chars(about)
}

fn text_chars(s: &str) -> Result<(), &'static str> {
    for c in s.chars() {
        if c.is_control() {
            return Err("has a control character");
        }
        if c == '|' {
            return Err("has a |");
        }
        if ('\u{e405}'..='\u{e407}').contains(&c) {
            return Err("has an alignment character");
        }
        if u32::from(c) > 0xffff {
            return Err("has a character the game cannot hold");
        }
    }
    Ok(())
}

/// A table row's value as a script writes it: `true`, `300s`, `none`, a
/// choice's name, else the number.
pub fn source_value(row: &settings::Row, value: i32) -> String {
    if row.zero_is_none && value == 0 {
        return "none".into();
    }
    match row.kind {
        Kind::Bool => (if value != 0 { "true" } else { "false" }).into(),
        Kind::Seconds { .. } => format!("{value}s"),
        Kind::Choice { names, .. } => names.iter().find(|n| n.value == value).map_or_else(|| value.to_string(), |n| n.name.to_string()),
        Kind::Int { .. } | Kind::Percent { .. } => value.to_string(),
    }
}

/// An option's raw value as a script writes it: an enum's value name, a
/// time in seconds, a bool, else the number.
pub fn option_source(ir: &Ir, name: &str, value: &OptionValue) -> String {
    let index = (0..ir.options.len()).find(|&i| ir.option_name(i) == name);
    let Some(index) = index else {
        return match value {
            OptionValue::Int(n) => n.to_string(),
            OptionValue::Bool(b) => b.to_string(),
            OptionValue::Name(s) => s.clone(),
        };
    };
    let o = &ir.options[index];
    let n = match value {
        OptionValue::Int(n) => *n,
        OptionValue::Bool(b) => i64::from(*b),
        OptionValue::Name(s) => return s.clone(),
    };
    // A time option is an int of whole seconds whose label the compiler
    // ends " (seconds)" (`lang::check::SECONDS_SUFFIX`).
    let label = ir.strings.get(o.label as usize).map_or("", String::as_str);
    match o.ty {
        crate::ty::Ty::Bool => (if n != 0 { "true" } else { "false" }).into(),
        crate::ty::Ty::Int if label.ends_with(crate::lang::check::SECONDS_SUFFIX) => format!("{n}s"),
        crate::ty::Ty::Enum(_) => {
            let values = ir.option_values(index);
            values.get((n - i64::from(o.lo)).max(0) as usize).map_or_else(|| n.to_string(), |v| v.to_string())
        }
        _ => n.to_string(),
    }
}

/// The preset as source: `preset "Name" {`, its about, its table rows by
/// index, its options in order, its record settings by number, then `}`.
/// `ir` names the options' values.
pub fn render(p: &Preset, ir: &Ir) -> String {
    let mut out = format!("preset {} {{\n", quote(&p.name));
    if let Some(about) = &p.about {
        out.push_str(&format!("    about {}\n", quote(about)));
    }
    for s in &p.settings {
        if let Some(row) = settings::row_at(s.index) {
            out.push_str(&format!("    {} = {}\n", row.name, source_value(row, s.value)));
        }
    }
    for (name, value) in &p.options {
        out.push_str(&format!("    {name} = {}\n", option_source(ir, name, value)));
    }
    for r in &p.raw {
        out.push_str(&format!("    setting_{} = {}\n", r.setting, r.value));
    }
    out.push('}');
    out
}

/// A string literal of `s`: quotes and backslashes escaped.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

/// Where a preset block sits in its source: from its `preset` word to its
/// closing brace, both as the parser saw them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: Pos,
    pub end: Pos,
}

/// The byte offset of `pos` in `src` (line and byte column, both from 1).
fn offset(src: &str, pos: Pos) -> Option<usize> {
    let mut line = 1u32;
    let mut at = 0usize;
    for l in src.split_inclusive('\n') {
        if line == pos.line {
            let col = pos.col.saturating_sub(1) as usize;
            return (col <= l.len()).then_some(at + col);
        }
        line += 1;
        at += l.len();
    }
    (line == pos.line && pos.col == 1).then_some(at)
}

/// The preset blocks of `src` by name, with their spans: what an editor
/// needs to rewrite one. A source that does not parse has none.
pub fn spans(src: &str) -> Vec<(String, Span)> {
    let Ok(tokens) = crate::lang::lex::lex(src) else { return Vec::new() };
    let (script, errors) = crate::lang::parse::parse_recovering(&tokens);
    if !errors.is_empty() {
        return Vec::new();
    }
    script.presets.iter().map(|p| (p.name.clone(), Span { start: p.pos, end: p.end })).collect()
}

/// `src` with the preset named `name` replaced by `text` (`render`'s), or
/// removed when `text` is `None`; a name the source has no block for is
/// added after the last preset, else at the end. `None` when the source
/// does not parse, so an editor never rewrites text it cannot read.
pub fn splice(src: &str, name: &str, text: Option<&str>) -> Option<String> {
    let tokens = crate::lang::lex::lex(src).ok()?;
    let (script, errors) = crate::lang::parse::parse_recovering(&tokens);
    if !errors.is_empty() {
        return None;
    }
    let found = script.presets.iter().find(|p| p.name == name);
    match (found, text) {
        (Some(p), text) => {
            let a = offset(src, p.pos)?;
            let b = offset(src, p.end)? + 1;
            let mut out = String::with_capacity(src.len());
            match text {
                Some(t) => {
                    out.push_str(&src[..a]);
                    out.push_str(t);
                    out.push_str(&src[b..]);
                }
                None => {
                    // The block's own lines go, with one blank line before it.
                    let head = src[..a].trim_end_matches([' ', '\t']);
                    let head = head.strip_suffix('\n').unwrap_or(head);
                    let head = head.strip_suffix('\n').unwrap_or(head);
                    out.push_str(head);
                    let tail = &src[b..];
                    if head.is_empty() {
                        out.push_str(tail.trim_start_matches('\n'));
                    } else {
                        out.push_str(tail);
                    }
                }
            }
            Some(out)
        }
        (None, None) => Some(src.to_string()),
        (None, Some(t)) => {
            let at = match script.presets.last() {
                Some(last) => offset(src, last.end)? + 1,
                None => src.trim_end().len(),
            };
            let mut out = String::with_capacity(src.len() + t.len() + 2);
            out.push_str(&src[..at]);
            out.push_str("\n\n");
            out.push_str(t);
            let tail = &src[at..];
            if tail.is_empty() {
                out.push('\n');
            } else {
                out.push_str(tail);
            }
            Some(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::{self, Severity};

    const SRC: &str = "rules \"Count\" 1\ntype slayer\npoints \"Kills\"\n\noption kill_points: int 1..5 = 1\nenum Pace { slow, fast }\noption pace: Pace = Pace.slow\noption grace: time 0s..30s = 5s\n\nsettings {\n    score_limit = 25\n}\n\npreset \"Pro\" {\n    about \"Fifty kills, no radar.\"\n    score_limit = 50\n    motion_sensor = false\n    kill_points = 2\n    pace = fast\n    grace = 10s\n    setting_15 = 1\n}\n\npreset \"Quick\" { time_limit = 300s }\n\non kill(victim, killer) {\n    if let k = killer {\n        score(k, kill_points)\n    }\n}\n";

    fn errors(src: &str) -> Vec<(&'static str, String)> {
        lang::diagnose(src)
            .diagnostics
            .into_iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| (d.code, d.message))
            .collect()
    }

    #[test]
    fn presets_compile_with_their_settings_options_and_record_settings() {
        let c = lang::diagnose(SRC);
        assert!(c.ir.is_some(), "{:?}", c.diagnostics);
        let names: Vec<&str> = c.presets.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Pro", "Quick"]);
        let pro = &c.presets[0];
        assert_eq!(pro.about.as_deref(), Some("Fifty kills, no radar."));
        let (score, _) = settings::named("score_limit").unwrap();
        assert!(pro.settings.iter().any(|s| s.index == score && s.value == 50));
        assert_eq!(pro.raw, [Raw { setting: 15, value: 1 }]);
        assert_eq!(
            pro.options,
            [
                ("kill_points".to_string(), OptionValue::Int(2)),
                ("pace".to_string(), OptionValue::Int(1)),
                ("grace".to_string(), OptionValue::Int(10)),
            ]
        );
        // The base settings stay under a preset that does not name them.
        let quick = &c.presets[1];
        let over = quick.settings_over(&c.ir.as_ref().unwrap().settings);
        assert!(over.iter().any(|s| s.index == score && s.value == 25));
    }

    #[test]
    fn presets_leave_the_scripts_hash_alone() {
        let without = "rules \"Count\" 1\ntype slayer\nuses slayer\n";
        let with = format!("{without}\npreset \"Pro\" {{ score_limit = 50 }}\n");
        assert_eq!(lang::compile(without).unwrap().id(), lang::compile(&with).unwrap().id());
    }

    #[test]
    fn a_preset_is_checked_as_the_settings_block_is() {
        let head = "rules \"T\" 1\ntype slayer\nuses slayer\n";
        let e = errors(&format!("{head}preset \"A\" {{ scor_limit = 5 }}\n"));
        assert_eq!(e[0].0, "setting.unknown");
        assert!(e[0].1.contains("score_limit"), "{e:?}");
        let e = errors(&format!("{head}preset \"A\" {{ lives = 1; lives = 2 }}\n"));
        assert_eq!(e[0].0, "setting.twice");
        let e = errors(&format!("{head}preset \"A\" {{ juggernaut_movement = 1 }}\n"));
        assert_eq!(e[0].0, "setting.type");
        let e = errors(&format!("{head}preset \"A\" {{ team_play = 3 }}\n"));
        assert_eq!(e[0].0, "setting.value");
        let e = errors(&format!("{head}preset \"A\" {{ lives = 1 }}\npreset \"a\" {{ lives = 2 }}\n"));
        assert_eq!(e[0].0, "preset.twice");
        let e = errors(&format!("{head}preset \"\" {{ lives = 1 }}\n"));
        assert_eq!(e[0].0, "preset.name");
        let e = errors(&format!("{head}preset \"A\" {{ setting_91 = 1 }}\n"));
        assert_eq!((e[0].0, e[0].1.as_str()), ("setting.raw", "setting_91 has a name: write team_play"));
    }

    #[test]
    fn an_option_value_outside_its_range_is_refused() {
        let src = SRC.replace("kill_points = 2", "kill_points = 9");
        let e = errors(&src);
        assert_eq!(e[0], ("setting.value", "kill_points is 1 to 5, and 9 is outside".to_string()));
        let src = SRC.replace("pace = fast", "pace = medium");
        assert_eq!(errors(&src)[0], ("setting.value", "pace is a Pace: slow, fast".to_string()));
    }

    #[test]
    fn preset_stays_a_name_in_a_handler() {
        let src = "rules \"T\" 1\ntype slayer\non tick {\n    let preset = 2\n    let x = preset\n}\n";
        assert!(lang::compile(src).is_ok());
    }

    #[test]
    fn render_writes_what_compiles_back_to_the_same_preset() {
        let c = lang::diagnose(SRC);
        let ir = c.ir.as_ref().unwrap();
        let text = render(&c.presets[0], ir);
        assert_eq!(
            text,
            "preset \"Pro\" {\n    about \"Fifty kills, no radar.\"\n    score_limit = 50\n    motion_sensor = false\n    kill_points = 2\n    pace = fast\n    grace = 10s\n    setting_15 = 1\n}"
        );
        let again = splice(SRC, "Pro", Some(&text)).unwrap();
        assert_eq!(again, SRC);
    }

    #[test]
    fn splice_replaces_adds_and_removes_one_block() {
        let c = lang::diagnose(SRC);
        let ir = c.ir.as_ref().unwrap();
        let mut quick = c.presets[1].clone();
        quick.name = "Quick".into();
        quick.about = Some("Five minutes.".into());
        let replaced = splice(SRC, "Quick", Some(&render(&quick, ir))).unwrap();
        assert!(replaced.contains("preset \"Quick\" {\n    about \"Five minutes.\"\n    time_limit = 300s\n}\n\non kill"), "{replaced}");
        let added = splice(SRC, "Long", Some(&render(&Preset::named("Long"), ir))).unwrap();
        let names: Vec<String> = lang::diagnose(&added).presets.into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["Pro", "Quick", "Long"]);
        assert!(added.contains("preset \"Quick\" { time_limit = 300s }\n\npreset \"Long\" {\n}\n\non kill"), "{added}");
        let removed = splice(SRC, "Pro", None).unwrap();
        let c = lang::diagnose(&removed);
        assert!(c.ir.is_some(), "{removed}");
        assert_eq!(c.presets.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Quick"]);
        assert!(removed.contains("    score_limit = 25\n}\n\npreset \"Quick\""), "{removed}");
        // A script with no preset gets its first at the end.
        let bare = "rules \"T\" 1\ntype slayer\nuses slayer\n";
        let first = splice(bare, "Pro", Some("preset \"Pro\" {\n    lives = 1\n}")).unwrap();
        assert_eq!(first, "rules \"T\" 1\ntype slayer\nuses slayer\n\npreset \"Pro\" {\n    lives = 1\n}\n");
        // Text that does not parse is never rewritten.
        assert_eq!(splice("rules \"T\" 1\nsettings {", "Pro", None), None);
    }

    #[test]
    fn raw_setting_names_are_record_numbers() {
        assert_eq!(raw_setting("setting_12"), Some(12));
        assert_eq!(raw_setting("setting_0"), Some(0));
        assert_eq!(raw_setting("setting_012"), None);
        assert_eq!(raw_setting("setting_112"), None);
        assert_eq!(raw_setting("settings"), None);
    }
}
