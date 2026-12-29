//! What a preset's form has in it: its settings by section and the
//! script's options, each with the control its values call for, what it is
//! and what the game type has.

use rules::preset::Preset;
use rules::form::Holds;
use variants::panel::script_view;
use variants::record::SettingId;

use crate::app::App;
use crate::app::game_setup::presets::{self, PresetEdit};

/// What a value of the form sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Setting(SettingId),
    Option(usize),
}

impl Target {
    pub(super) fn edit(self, value: i32) -> PresetEdit {
        match self {
            Self::Setting(id) => PresetEdit::Set { id, value },
            Self::Option(index) => PresetEdit::Option { index, value },
        }
    }
}

/// The control a value gets.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Control {
    /// An on and an off, as (off, on).
    Switch(i32, i32),
    /// Named values, `(value, name)` in the order they are listed.
    Choice(Vec<(i32, String)>),
    /// A number, and the least and the most it can be.
    Number(Option<(i32, i32)>),
}

/// A row of the form.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Line {
    /// Its part's id.
    pub id: String,
    pub target: Target,
    pub name: String,
    pub help: String,
    pub control: Control,
    pub value: i32,
    /// What the game type has, if that is known.
    pub own: Option<i32>,
    /// The preset sets it.
    pub set: bool,
    /// What a number counts.
    pub unit: &'static str,
    /// What the number means, where the number does not say: `8 minutes`.
    pub meaning: String,
}

impl Line {
    /// Record field 10 is the common time limit in seconds. Disc-supplied
    /// choices keep their own labels and values.
    pub(super) fn minutes(&self) -> bool {
        matches!(self.target, Target::Setting(SettingId(10))) && matches!(self.control, Control::Number(_))
    }

    /// The preset has another value than the game type.
    pub(super) fn changed(&self) -> bool {
        self.set && self.own != Some(self.value)
    }

    /// `value` as its control shows it.
    pub(super) fn words(&self, value: i32) -> String {
        match &self.control {
            Control::Switch(_, on) => if value == *on { "On" } else { "Off" }.to_owned(),
            Control::Choice(names) => names.iter().find(|(v, _)| *v == value).map_or_else(|| value.to_string(), |(_, name)| name.clone()),
            Control::Number(_) if self.minutes() => format!("{} min", format!("{:.2}", value as f64 / 60.0).trim_end_matches('0').trim_end_matches('.')),
            Control::Number(_) if !self.unit.is_empty() => format!("{value} {}", self.unit),
            Control::Number(_) => value.to_string(),
        }
    }

    /// `value` as near as the row can hold it.
    pub(super) fn held(&self, value: f32) -> i32 {
        let whole = value.round() as i32;
        match self.control {
            Control::Number(Some((lo, hi))) => whole.clamp(lo, hi),
            _ => whole,
        }
    }

    /// The value another row's words are here, when they are one.
    pub(super) fn read(&self, words: &str) -> Option<i32> {
        match &self.control {
            Control::Switch(off, on) => [("Off", *off), ("On", *on)].into_iter().find(|(word, _)| *word == words).map(|(_, v)| v),
            Control::Choice(names) => names.iter().find(|(_, name)| name == words).map(|(v, _)| *v),
            Control::Number(_) if self.minutes() && words.ends_with(" min") => {
                words.trim_end_matches(" min").parse::<f32>().ok().filter(|v| v.is_finite()).map(|m| self.held(m * 60.0))
            }
            Control::Number(_) => {
                let words = words.trim().strip_suffix(self.unit).unwrap_or(words).trim();
                words.parse::<i32>().ok().map(|n| self.held(n as f32))
            }
        }
    }
}

/// A section of the form.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Section {
    pub id: String,
    pub name: String,
    pub lines: Vec<Line>,
}

/// The names that stand for no one choice (the map's own, none, a random
/// one): a long list has them first.
fn general(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), "map default" | "none" | "random" | "random set" | "default" | "off")
}

/// Choices past which they are listed from A to Z rather than in the
/// game's order.
const MANY: usize = 10;

fn listed(mut names: Vec<(i32, String)>) -> Control {
    if names.len() > MANY {
        names.sort_by_key(|(_, name)| (!general(name), name.to_lowercase()));
    }
    Control::Choice(names)
}

/// The two values of a setting that is an on and an off, as (off, on): the
/// choices are Off and On, No and Yes, or Disabled and Enabled.
fn switch_values(choices: &[(i32, String)]) -> Option<(i32, i32)> {
    let [a, b] = choices else { return None };
    let (la, lb) = (a.1.trim().to_lowercase(), b.1.trim().to_lowercase());
    [("off", "on"), ("no", "yes"), ("disabled", "enabled")].into_iter().find_map(|(off, on)| {
        if la == off && lb == on {
            Some((a.0, b.0))
        } else if la == on && lb == off {
            Some((b.0, a.0))
        } else {
            None
        }
    })
}

/// A setting's control. The schema's choices when it has them (a disc's):
/// an on and an off is a box, else a list. With none (the built-in
/// model), the rules table's row for it on `carrier` decides: a bool or a
/// setting that holds only 0 and 1 is a box, a row with named values a
/// list of them (the value `now` added as "n (unnamed)" when no name is its),
/// anything else a number.
fn control_of(id: SettingId, choices: &[(i32, String)], carrier: u8, now: i32) -> Control {
    if !choices.is_empty() {
        return switch_values(choices).map_or_else(|| listed(choices.to_vec()), |(off, on)| Control::Switch(off, on));
    }
    let row = presets::table_row(id, carrier);
    let bounds = presets::setting_bounds(id);
    if row.is_some_and(|r| r.kind == rules::settings::Kind::Bool) || bounds == Some((0, 1)) {
        return Control::Switch(0, 1);
    }
    // Rounds is a count in the table, but each value is a named length.
    let mut names: Vec<(i32, String)> = if row.is_some_and(|r| r.name == "rounds") {
        presets::ROUNDS.iter().map(|(v, name)| (*v, (*name).to_owned())).collect()
    } else {
        let mut names: Vec<_> = row.map(|r| r.kind.names()).unwrap_or_default().iter().map(|n| (n.value, n.label.to_owned())).collect();
        names.sort_by_key(|(v, _)| *v);
        names
    };
    if names.is_empty() {
        return Control::Number(bounds);
    }
    if !names.iter().any(|(v, _)| *v == now) {
        names.push((now, format!("{now} (unnamed)")));
        names.sort_by_key(|(v, _)| *v);
    }
    listed(names)
}

/// A number's name: its title, with the unit when the title leaves it out.
fn number_name(title: &str, row: Option<&rules::settings::Row>) -> String {
    if row.is_some_and(|r| r.name == "time_limit") {
        return "Time limit".into();
    }
    let seconds = row.is_some_and(|r| matches!(r.kind, rules::settings::Kind::Seconds { .. }));
    if seconds && !title.to_lowercase().contains("second") { format!("{title} (seconds)") } else { title.to_owned() }
}

/// The Match inspector's order for the known pages. Unknown pages keep
/// their source order after the named sections.
fn page_heading(id: u32, title: &str) -> (u8, &str) {
    match id {
        31..=40 => (0, "Teams"),
        0..=8 | 10 => (1, "Match"),
        13..=21 => (2, title.strip_suffix(" options").unwrap_or(title)),
        9 => (4, "Players"),
        11 => (5, "Vehicles"),
        12 => (6, "Weapons on the map"),
        _ => (7, title),
    }
}

/// What the game would not take of the picked preset, each by its setting's
/// name.
pub(super) fn issues(app: &App) -> Vec<String> {
    let Some(e) = app.game_setup.presets.editor() else { return Vec::new() };
    e.issues().iter().map(|issue| e.schema().words(issue)).collect()
}

/// Every named value of the selected preset or the underlying game type.
pub(super) fn sections(app: &mut App, p: Option<&Preset>) -> Vec<Section> {
    let own = app.preset_defaults().cloned();
    let ir = app.presets_parsed().ir.clone();
    let Some(e) = app.game_setup.presets.editor() else { return Vec::new() };
    let record = if p.is_some() { e.current() } else { own.as_ref() };
    let mut out = Vec::new();
    if let Some(v) = record {
        setting_sections(e, v, own.as_ref(), p, &mut out);
    }
    if let Some(ir) = ir {
        let picked = record.filter(|_| p.is_some()).map(|v| script_view(&ir, v));
        let lines: Vec<Line> = rules::form::declared(&ir).into_iter().enumerate().map(|(index, o)| {
            let unit = o.unit();
            let value = picked.as_ref().and_then(|view| view.options.get(index)).map_or(o.default, |o| o.value);
            Line {
                id: format!("preset-option-{index}"),
                target: Target::Option(index),
                set: p.is_some_and(|p| p.options.iter().any(|(name, _)| *name == o.name)),
                name: if o.label.is_empty() { o.name } else { o.label },
                help: o.about,
                control: match o.holds {
                    Holds::Switch => Control::Switch(0, 1),
                    Holds::Number | Holds::Time => Control::Number(Some((o.lo, o.hi))),
                    Holds::Choice => listed((o.lo..).zip(o.names).collect()),
                },
                value,
                own: Some(o.default),
                unit,
                meaning: String::new(),
            }
        }).collect();
        if !lines.is_empty() {
            out.push((3, Section { id: "preset-options".into(), name: "Script options".into(), lines }));
        }
    }
    out.sort_by_key(|(order, _)| *order);
    out.into_iter().map(|(_, section)| section).collect()
}

fn setting_sections(
    editor: &variants::VariantEditor,
    record: &variants::GameVariant,
    own: Option<&variants::GameVariant>,
    preset: Option<&Preset>,
    out: &mut Vec<(u8, Section)>,
) {
    let carrier = record.game_type().engine() as u8;
    let set = preset.map(|p| presets::preset_setting_ids(p, carrier)).unwrap_or_default();
    for page in editor.schema().pages_for(record.game_type()) {
        let mut lines = Vec::new();
        for id in page.settings.iter().copied() {
            let (Some(def), Some(value)) = (editor.schema().settings.get(&id), record.get(id)) else { continue };
            if presets::unidentified(id, &def.title) {
                continue;
            }
            let choices: Vec<(i32, String)> = def.choices.iter().map(|c| (c.value, c.label.to_string())).collect();
            let control = control_of(id, &choices, carrier, value);
            let number = matches!(control, Control::Number(_));
            lines.push(Line {
                id: format!("preset-set-{}", id.0),
                target: Target::Setting(id),
                name: if number { number_name(&def.title, presets::table_row(id, carrier)) } else { def.title.to_string() },
                help: def.help.to_string(),
                value,
                own: own.and_then(|d| d.get(id)),
                set: set.contains(&id.0),
                unit: "",
                meaning: if number { presets::number_meaning(id, carrier, value).unwrap_or_default() } else { String::new() },
                control,
            });
        }
        if !lines.is_empty() {
            let (order, title) = page_heading(page.id, &page.title);
            out.push((order, Section { id: format!("preset-page-{}", page.id), name: title.to_owned(), lines }));
        }
    }
}

/// How many of a preset's values the form shows, and how many it has that
/// the form does not, set by lines no source has a name for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Count {
    pub changed: usize,
    pub unshown: usize,
}

impl Count {
    pub(super) fn words(self) -> String {
        match (self.changed, self.unshown) {
            (0, 0) => "No changes".to_owned(),
            (c, 0) => format!("{c} changed"),
            (0, u) => format!("{u} set in Script"),
            (c, u) => format!("{c} changed +{u}"),
        }
    }

    /// The values only the script shows, in a sentence.
    pub(super) fn rest(self) -> Option<String> {
        match self.unshown {
            0 => None,
            1 => Some("Open Script to see one more value without a name".to_owned()),
            n => Some(format!("Open Script to see {n} more values without names")),
        }
    }
}

/// The [`Count`] of each preset of the file; `None` while the form has no
/// record to count against.
pub(super) fn counts(app: &mut App) -> Option<Vec<Count>> {
    let all = app.presets_parsed().presets.clone();
    let first = all.first()?.clone();
    app.game_setup.presets.editor()?.current()?;
    let form: Vec<Line> = sections(app, Some(&first)).into_iter().flat_map(|s| s.lines).collect();
    let engine = app.game_setup.presets.editor()?.current()?.game_type().engine() as u8;
    let ir = app.presets_parsed().ir.clone();
    let options: Vec<String> = ir.map(|ir| (0..ir.options.len()).map(|n| ir.option_name(n).to_string()).collect()).unwrap_or_default();
    Some(
        all.iter()
            .map(|p| {
                let set = presets::preset_setting_ids(p, engine);
                let changed = form
                    .iter()
                    .filter(|line| match line.target {
                        Target::Setting(id) => set.contains(&id.0),
                        Target::Option(index) => options.get(index).is_some_and(|name| p.options.iter().any(|(n, _)| n == name)),
                    })
                    .count();
                Count { changed, unshown: p.len().saturating_sub(changed) }
            })
            .collect(),
    )
}

/// The byte of `text` at `line` and `col` (from 1; a column counts
/// characters), or the end of the text past it.
pub(super) fn byte_at(text: &str, line: u32, col: u32) -> usize {
    let mut start = 0;
    for (n, l) in text.split_inclusive('\n').enumerate() {
        if n + 1 == line as usize {
            let into = l.char_indices().nth(col.saturating_sub(1) as usize).map_or(l.trim_end_matches('\n').len(), |(i, _)| i);
            return start + into;
        }
        start += l.len();
    }
    text.len()
}

/// The lines of the script shown over the one with the error.
const BEFORE: usize = 2;

/// The script as far as `line`, a few lines of it with their numbers, each
/// no longer than `room` letters, and a caret under `col`. A line longer
/// than that is cut round the caret.
pub(super) fn excerpt(text: &str, line: u32, col: u32, room: usize) -> Vec<String> {
    let (line, col) = (line.max(1) as usize, col.max(1) as usize - 1);
    let digits = line.to_string().len();
    let room = room.saturating_sub(digits + 2).max(8);
    let from = if col < room { 0 } else { col - room / 2 };
    let mut out: Vec<String> = text
        .lines()
        .enumerate()
        .take(line)
        .skip(line.saturating_sub(BEFORE + 1))
        .map(|(n, body)| format!("{:>digits$}  {}", n + 1, body.chars().skip(from).take(room).collect::<String>()))
        .collect();
    out.push(format!("{}^", " ".repeat(digits + 2 + col - from)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::game_setup::presets::{number_meaning, preset_summary};

    /// Slayer's engine index.
    const SLAYER: u8 = 2;

    /// With no disc, the rules table decides: a bool and a 0 or 1 setting
    /// are boxes, named values a list (an unnamed value kept as
    /// "n (unnamed)"), a count a number.
    #[test]
    fn the_built_in_model_gives_each_setting_its_control() {
        // Motion sensor (a bool) and setting 12 (a flag bit).
        assert_eq!(control_of(SettingId(20), &[], SLAYER, 1), Control::Switch(0, 1));
        assert_eq!(control_of(SettingId(12), &[], SLAYER, 0), Control::Switch(0, 1));
        // Shields: every value named.
        let Control::Choice(shields) = control_of(SettingId(19), &[], SLAYER, 0) else { panic!("shields is a list") };
        assert_eq!(shields.iter().map(|(_, l)| l.as_str()).collect::<Vec<_>>(), ["Normal", "None", "Overshields"]);
        // Light vehicle 0 is the map's own; a value the table does not
        // name (4) is listed as itself.
        let Control::Choice(light) = control_of(SettingId(76), &[], SLAYER, 0) else { panic!("a vehicle set is a list") };
        assert_eq!(light.first(), Some(&(0, "Map Default".to_owned())));
        assert!(light.iter().any(|(v, l)| *v == 1 && l == "Warthog"));
        let Control::Choice(odd) = control_of(SettingId(76), &[], SLAYER, 4) else { panic!("a vehicle set is a list") };
        assert!(odd.contains(&(4, "4 (unnamed)".to_owned())), "{odd:?}");
        // Score to win and the time limit are numbers.
        assert!(matches!(control_of(SettingId(2), &[], SLAYER, 25), Control::Number(_)));
        assert!(matches!(control_of(SettingId(10), &[], SLAYER, 480), Control::Number(_)));
        // A disc's choices win.
        let disc = [(0, "Off".to_owned()), (1, "On".to_owned())];
        assert_eq!(control_of(SettingId(10), &disc, SLAYER, 0), Control::Switch(0, 1));
    }

    #[test]
    fn minutes_round_trip_to_whole_seconds() {
        let line = Line {
            id: "time".into(), target: Target::Setting(SettingId(10)), name: "Time limit".into(),
            help: String::new(), control: Control::Number(None), value: 720, own: None,
            set: true, unit: "", meaning: String::new(),
        };
        assert_eq!(line.words(720), "12 min");
        for seconds in 0..=3600 {
            assert_eq!(line.read(&line.words(seconds)), Some(seconds));
        }
    }

    /// Rounds is a list of lengths; a 0 that means more than 0 says so; a
    /// time of a minute or more is said in words.
    #[test]
    fn a_number_says_what_its_value_means() {
        let Control::Choice(rounds) = control_of(SettingId(0), &[], SLAYER, 0) else { panic!("rounds is a list") };
        assert_eq!(rounds.first(), Some(&(0, "1 round".to_owned())));
        assert_eq!(rounds.last(), Some(&(6, "First to 4".to_owned())));
        assert_eq!(number_meaning(SettingId(2), SLAYER, 0).as_deref(), Some("No limit"));
        assert_eq!(number_meaning(SettingId(2), SLAYER, 25), None);
        assert_eq!(number_meaning(SettingId(10), SLAYER, 0).as_deref(), Some("No limit"));
        assert_eq!(number_meaning(SettingId(10), SLAYER, 480).as_deref(), Some("8 minutes"));
        assert_eq!(number_meaning(SettingId(16), SLAYER, 0).as_deref(), Some("Unlimited"));
        assert_eq!(number_meaning(SettingId(16), SLAYER, 3), None);
        assert_eq!(number_meaning(SettingId(17), SLAYER, 5), None);
    }

    /// A long list has the names that are no one choice first, then the
    /// rest from A to Z.
    #[test]
    fn many_choices_are_in_the_order_of_their_names() {
        let names = ["Sword", "None", "Magnum", "Random", "b", "c", "d", "e", "f", "g", "h"];
        let Control::Choice(got) = listed((0..).zip(names.map(str::to_owned)).collect()) else { panic!("a list") };
        assert_eq!(got[..3].iter().map(|(_, l)| l.as_str()).collect::<Vec<_>>(), ["None", "Random", "b"]);
        assert_eq!(got.last(), Some(&(0, "Sword".to_owned())));
    }

    /// A preset of only values the form has no row for never reads as
    /// changing nothing.
    #[test]
    fn a_list_row_counts_the_values_only_rules_shows() {
        let words = |changed, unshown| Count { changed, unshown }.words();
        assert_eq!(words(0, 0), "No changes");
        assert_eq!(words(3, 0), "3 changed");
        assert_eq!(words(0, 2), "2 set in Script");
        assert_eq!(words(3, 2), "3 changed +2");
    }

    /// A preset in one line, in plain words.
    #[test]
    fn a_preset_is_summed_up_in_a_line() {
        let parsed = presets::parse(
            "rules \"T\" 1\ntype slayer\nuses slayer\n\npreset \"Long\" {\n    score_limit = 50\n    time_limit = 600s\n    shields = overshields\n    motion_sensor = false\n}\n",
        );
        let p = parsed.presets.first().expect("one preset");
        assert_eq!(preset_summary(p), "First to 50 \u{b7} Time limit: 10 minutes \u{b7} Shields: Overshields \u{b7} Motion sensor off");
    }

    #[test]
    fn an_error_s_line_and_column_is_a_byte_of_the_text() {
        assert_eq!(byte_at("ab\ncd\nef\n", 2, 2), 4);
        // A column counts characters, not bytes.
        assert_eq!(byte_at("\u{e9}1\nxy", 1, 2), 2);
        // Past the end, the end.
        assert_eq!(byte_at("ab\ncd\n", 9, 1), 6);
    }

    #[test]
    fn an_excerpt_has_its_caret_under_the_error_however_long_the_line() {
        assert_eq!(excerpt("one\ntwo\nthree\nfour\n", 3, 2, 80), ["1  one", "2  two", "3  three", "    ^"]);
        let long = format!("{}]", "1 + ".repeat(64));
        let cut = excerpt(&long, 1, 257, 60);
        let at = cut[1].len() - 1;
        assert_eq!(cut[0].as_bytes()[at], b']', "{cut:#?}");
        assert!(cut[0].len() <= 60);
    }

    #[test]
    fn a_time_says_its_unit_once() {
        let respawn = presets::table_row(SettingId(17), SLAYER);
        assert_eq!(number_name("Respawn time", respawn), "Respawn time (seconds)");
        assert_eq!(number_name("Respawn time (seconds)", respawn), "Respawn time (seconds)");
        assert_eq!(number_name("Lives per round", None), "Lives per round");
    }

    #[test]
    fn an_on_and_an_off_is_a_box_in_either_order() {
        assert_eq!(switch_values(&[(0, "Off".into()), (1, "On".into())]), Some((0, 1)));
        assert_eq!(switch_values(&[(1, "Yes".into()), (0, "No".into())]), Some((0, 1)));
        assert_eq!(switch_values(&[(0, "Low".into()), (1, "High".into())]), None);
    }
}
