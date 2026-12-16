//! The game type page's Presets lens (docs/apps/studio/game-setup.md,
//! "Presets"): the `preset` blocks of the open `.rules` file
//! (docs/formats/rules/rules-presets.md), each a named variant of the game
//! type. The source is the one truth: the lens reads the presets from the
//! script's text, and every change it makes writes the preset back into
//! that text (`rules::preset::render`, `splice`) as one step of the lens's
//! own history, so the file's one Save saves the rules and the presets
//! together.
//!
//! The form is the library's `variants::VariantEditor` over the preset's
//! record (`variants::game_type::record_for_preset`): a setting changed in
//! it is read back as a preset (`preset_of`) and spliced in. The record is
//! made again whenever the text changes, so an edit in the Rules lens shows
//! here at once.
//!
//! A `.h2variant` is what a playlist, Live and the game's store take:
//! Export writes one (`from_preset`), Import makes one a preset of this
//! file (`variants::game_type::import`), and Playtest writes one to a cache
//! file and starts it through Launch.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rules::preset::{self, Preset};
use serde_json::{Value, json};
use variants::game_type as presets_of;
use variants::record::SettingId;
use variants::{GameType, VariantEditor, portable};

use super::steps::Steps;
use crate::app::App;

/// The folder of the data root the game reads `.h2variant` files from
/// (`game_core::game_variants::store::DIR`): Launch lists them.
pub const DIR: &str = "game-variants";

/// The name a new preset starts from.
pub const NEW_NAME: &str = "New preset";

/// An edit of the open game type's presets: what the lens's controls send
/// and `game_type.preset.*` makes through the same function.
#[derive(Clone, Debug, PartialEq)]
pub enum PresetEdit {
    /// Show preset `name` in the form.
    Select(String),
    /// One record setting of the selected preset.
    Set { id: SettingId, value: i32 },
    /// One of the script's options (its index in the IR), in its own terms.
    Option { index: usize, value: i32 },
    /// The selected preset's about; empty takes it out.
    About(String),
    /// Commit the numbers being typed in the settings' fields
    /// ([`PresetsPage::drafts`]): Enter, Tab or a click elsewhere.
    Commit,
    /// A new preset, under a free name, with nothing set.
    New,
    /// A copy of the selected preset, under a free name.
    Duplicate,
    /// The selected preset's new name.
    Rename(String),
    /// Take the selected preset out of the file.
    Delete,
    /// A `.h2variant` file made a preset of this file.
    Import(PathBuf),
    /// The selected preset written as a `.h2variant` file.
    Export(PathBuf),
    /// Start the selected preset in Launch on the open level.
    Playtest,
}

/// What the open script's text holds of its presets, read once per text.
#[derive(Clone, Debug, Default)]
pub struct Parsed {
    pub ir: Option<rules::Ir>,
    pub presets: Vec<Preset>,
    /// Why the text gives no presets: its first error, with its line.
    pub problem: Option<String>,
    /// That error alone, and its line and column (from 1) when it has one.
    pub error: Option<(String, Option<(u32, u32)>)>,
}

/// The lens's state. The form's editor is made when the lens is first used,
/// from the open source's setting definitions.
#[derive(Default)]
pub struct PresetsPage {
    editor: Option<VariantEditor>,
    /// What the editor was built without, said to the user.
    pub note: Option<&'static str>,
    /// Built from the disc's definitions rather than the built-in model.
    from_disc: bool,
    /// The preset the form shows, by name.
    pub selected: Option<String>,
    /// The numbers being typed in settings' fields, as typed, one per
    /// setting: committed on Enter, Tab or a click elsewhere, and before
    /// Save, Export or Playtest ([`App::presets_flush`]). Text the setting
    /// cannot take ([`draft_problem`]) stays at its own field, with why,
    /// until it is corrected or Escape puts back the value.
    pub drafts: BTreeMap<SettingId, String>,
    /// The text the presets were read from, and what it gave.
    parsed: Option<(String, Parsed)>,
    /// The text and preset the form's record was made from.
    built: Option<(String, String)>,
    /// The text the game type's own values were read from, and the record
    /// they make: what a setting the preset leaves alone holds.
    defaults: Option<(String, Option<variants::GameVariant>)>,
    /// Why the selected preset has no form: its record is refused.
    pub refused: Option<String>,
    /// The lens's history: the script's text before each change it made.
    steps: Steps<String>,
    /// The text after the newest step: a history whose text was since
    /// typed over in the Rules lens is dropped, so Undo never takes those
    /// letters back with it.
    stepped: Option<String>,
}

impl PresetsPage {
    pub fn editor(&self) -> Option<&VariantEditor> {
        self.editor.as_ref()
    }

    /// The lens's own history can undo, and redo, for `text`.
    pub fn can(&self, text: &str) -> (bool, bool) {
        if self.stepped.as_deref() != Some(text) {
            return (false, false);
        }
        (self.steps.can_undo(), self.steps.can_redo())
    }
}

/// One preset as the list shows it: its name, how many values it sets, its
/// about.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    pub name: String,
    pub values: usize,
    pub about: Option<String>,
}

impl Listed {
    /// "3 values", "1 value", "No values".
    pub fn values_text(&self) -> String {
        values_text(self.values)
    }
}

/// "3 values", "1 value", "No values".
pub fn values_text(n: usize) -> String {
    match n {
        0 => "No values".into(),
        1 => "1 value".into(),
        n => format!("{n} values"),
    }
}

/// The text's presets and its IR, or why it has none.
pub fn parse(text: &str) -> Parsed {
    let c = rules::lang::diagnose(text);
    let error = c.ir.is_none().then(|| match c.errors().next() {
        Some(d) => (d.message.clone(), Some((d.pos.line, d.pos.col))),
        None => ("The script does not build".to_owned(), None),
    });
    let problem = error.as_ref().map(|(message, at)| match at {
        Some((line, _)) => format!("line {line}: {message}"),
        None => "the script does not build".to_owned(),
    });
    Parsed { ir: c.ir, presets: c.presets, problem, error }
}

/// The values the rounds setting (0) holds, by name: the round resolution
/// ends the game after 1, 2, 4 or 6 rounds, or when a player or team has
/// won 2, 3 or 4 (docs/formats/rules/notes/2026-11-27-next-round.md, "The
/// round resolution").
pub const ROUNDS: [(i32, &str); 7] =
    [(0, "1 round"), (1, "2 rounds"), (2, "4 rounds"), (3, "6 rounds"), (4, "First to 2"), (5, "First to 3"), (6, "First to 4")];

/// What a number setting's value means, said beside its field: "No limit"
/// for a score or time limit of 0, "Off" for another setting whose 0 is
/// none (a hill that never moves), "Unlimited" lives at 0 (the round start
/// gives a player -1 lives for 0: docs/formats/rules/notes/
/// 2026-11-23-round-start-and-player-quit.md), a time of a minute or more
/// in words. `None` where the number says it all.
pub fn number_meaning(id: SettingId, carrier: u8, value: i32) -> Option<String> {
    let index = rules::settings::TABLE.iter().position(|r| r.setting(carrier) == Some(id.0))?;
    let row = &rules::settings::TABLE[index];
    if value == 0 {
        if row.name == "lives" {
            return Some("Unlimited".into());
        }
        if row.zero_is_none {
            return Some(if row.name.ends_with("_limit") { "No limit" } else { "Off" }.into());
        }
    }
    match row.kind {
        rules::settings::Kind::Seconds { .. } if value >= 60 => Some(rules::settings::value_label(index as u16, value)),
        _ => None,
    }
}

/// One line of what preset `p` changes, in plain words and the file's
/// order: "First to 50 · Time limit: 8 minutes · Shields: Overshields ·
/// Motion sensor off", each value named by what it is. The script's
/// options and values with no row are counted at the end.
pub fn preset_summary(p: &Preset) -> String {
    use rules::settings::Kind;
    let mut parts: Vec<String> = Vec::new();
    for s in &p.settings {
        let Some(row) = rules::settings::row_at(s.index) else { continue };
        let label = row.label.to_lowercase();
        let label = label[..1].to_uppercase() + &label[1..];
        let words = rules::settings::value_label(s.index, s.value);
        parts.push(match (row.name, row.kind) {
            ("score_limit", _) if s.value == 0 => "No score limit".into(),
            ("score_limit", _) => format!("First to {}", s.value),
            ("time_limit", _) if s.value == 0 => "No time limit".into(),
            ("time_limit", _) => format!("Time limit: {words}"),
            ("lives", _) if s.value == 0 => "Unlimited lives".into(),
            ("lives", _) => format!("{} {}", s.value, if s.value == 1 { "life" } else { "lives" }),
            (_, Kind::Bool) => format!("{label} {}", if s.value != 0 { "on" } else { "off" }),
            // A choice says what it is a choice of: "Shields: Overshields",
            // never a bare "None".
            _ => format!("{label}: {words}"),
        });
    }
    let more = p.raw.len() + p.options.len();
    if more > 0 {
        parts.push(if more == 1 { "1 more".into() } else { format!("{more} more") });
    }
    parts.join(" \u{b7} ")
}

impl App {
    /// The open script's presets, read again when its text changed.
    pub fn presets_parsed(&mut self) -> &Parsed {
        let page = &mut self.game_setup.presets;
        if page.parsed.as_ref().is_none_or(|(t, _)| *t != self.rules.text) {
            page.parsed = Some((self.rules.text.clone(), parse(&self.rules.text)));
        }
        &self.game_setup.presets.parsed.as_ref().expect("just read").1
    }

    /// The list: every preset of the open script, in source order.
    pub fn presets_listed(&mut self) -> Vec<Listed> {
        self.presets_parsed()
            .presets
            .iter()
            .map(|p| Listed { name: p.name.clone(), values: p.len(), about: p.about.clone() })
            .collect()
    }

    /// The form's editor, made on first use (and again while it was made
    /// without the disc, nothing is open and a source has since opened).
    pub(crate) fn presets_editor(&mut self) -> &mut VariantEditor {
        let page = &self.game_setup.presets;
        let stale = page.editor.as_ref().is_some_and(|e| e.current().is_none()) && !page.from_disc && self.source.is_some();
        if page.editor.is_none() || stale {
            let data = self.data_root();
            let (editor, note) = editor_core::variant_sources::editor(self.source.as_ref(), Some(data.as_path()));
            let page = &mut self.game_setup.presets;
            page.from_disc = self.source.is_some() && note != Some(editor_core::variant_sources::NO_DISC);
            page.note = note;
            page.editor = Some(editor);
            page.built = None;
        }
        self.game_setup.presets.editor.as_mut().expect("just made")
    }

    /// The game type's own values: the record its script makes with no
    /// preset, read again when the text changes. A setting a preset does
    /// not set holds its value here; setting it back takes the line out.
    pub fn preset_defaults(&mut self) -> Option<&variants::GameVariant> {
        let text = self.rules.text.clone();
        if self.game_setup.presets.defaults.as_ref().is_none_or(|(t, _)| *t != text) {
            let made = self.presets_parsed().ir.as_ref().and_then(|ir| portable::record_for(ir, &[]).ok());
            self.game_setup.presets.defaults = Some((text, made));
        }
        self.game_setup.presets.defaults.as_ref().and_then(|(_, v)| v.as_ref())
    }

    /// The selected preset as the text holds it now.
    pub fn preset_selected(&mut self) -> Option<Preset> {
        let name = self.game_setup.presets.selected.clone()?;
        self.presets_parsed().presets.iter().find(|p| p.name == name).cloned()
    }

    /// Bring the lens up to the text: a selection the text no longer holds
    /// moves to its first preset, and the form's record is made again from
    /// the selected preset when the text or the selection changed. The
    /// numbers being typed stay over a change the lens made itself.
    pub fn presets_sync(&mut self) {
        self.presets_editor();
        let text = self.rules.text.clone();
        let names: Vec<String> = self.presets_parsed().presets.iter().map(|p| p.name.clone()).collect();
        // A source that does not parse keeps its pick until it does.
        let problem = self.presets_parsed().problem.is_some();
        let lost = self.game_setup.presets.selected.as_ref().is_none_or(|s| !names.contains(s));
        if lost && (!names.is_empty() || !problem) {
            self.game_setup.presets.selected = names.first().cloned();
        }
        let Some(name) = self.game_setup.presets.selected.clone() else {
            let page = &mut self.game_setup.presets;
            page.built = None;
            page.refused = None;
            if let Some(e) = page.editor.as_mut() {
                e.close();
            }
            return;
        };
        let key = (text.clone(), name.clone());
        if self.game_setup.presets.built.as_ref() == Some(&key) {
            return;
        }
        let own = self.game_setup.presets.stepped.as_deref() == Some(text.as_str());
        let parsed = self.presets_parsed().clone();
        let (Some(ir), Some(p)) = (parsed.ir.as_ref(), parsed.presets.iter().find(|p| p.name == name)) else {
            // Not built: the lens shows why and keeps the form away.
            return;
        };
        let made = presets_of::record_for_preset(ir, p);
        let page = &mut self.game_setup.presets;
        if !own {
            page.drafts.clear();
        }
        page.built = Some(key);
        match made {
            Ok(v) => {
                page.refused = None;
                page.editor.as_mut().expect("made above").open_record(v);
            }
            Err(why) => {
                page.refused = Some(why.to_string());
                page.editor.as_mut().expect("made above").close();
            }
        }
    }

    /// The presets' text with the change `edit` makes, or why not. The text
    /// is the script's as the lens read it; nothing is written here.
    fn preset_text(&mut self, edit: &PresetEdit) -> Result<(String, Option<String>), String> {
        let parsed = self.presets_parsed().clone();
        let src = self.rules.text.clone();
        let Some(ir) = parsed.ir.as_ref() else {
            return Err(format!(
                "the script does not build ({}): fix it in the Rules lens first",
                parsed.problem.as_deref().unwrap_or("see Problems")
            ));
        };
        let taken: Vec<String> = parsed.presets.iter().map(|p| p.name.to_lowercase()).collect();
        let selected = self.preset_selected();
        let need = || selected.clone().ok_or_else(|| "no preset is selected: New makes one".to_owned());
        let splice = |name: &str, text: Option<&str>| {
            preset::splice(&src, name, text).ok_or_else(|| "the script does not parse: fix it in the Rules lens first".to_owned())
        };
        match edit {
            PresetEdit::New => {
                if parsed.presets.len() >= preset::MAX_PRESETS {
                    return Err(format!("a game type holds at most {} presets", preset::MAX_PRESETS));
                }
                let name = presets_of::free_name(NEW_NAME, &taken);
                let p = Preset::named(&name);
                Ok((splice(&name, Some(&preset::render(&p, ir)))?, Some(name)))
            }
            PresetEdit::Duplicate => {
                let mut p = need()?;
                if parsed.presets.len() >= preset::MAX_PRESETS {
                    return Err(format!("a game type holds at most {} presets", preset::MAX_PRESETS));
                }
                p.name = presets_of::free_name(&p.name, &taken);
                Ok((splice(&p.name, Some(&preset::render(&p, ir)))?, Some(p.name)))
            }
            PresetEdit::Rename(new) => {
                let mut p = need()?;
                let new = new.trim();
                preset::check_name(new).map_err(|why| format!("the name {why}"))?;
                if new != p.name && taken.contains(&new.to_lowercase()) && !p.name.eq_ignore_ascii_case(new) {
                    return Err(format!("{new} is taken: another preset of this game type has that name"));
                }
                let old = std::mem::replace(&mut p.name, new.to_owned());
                Ok((splice(&old, Some(&preset::render(&p, ir)))?, Some(p.name)))
            }
            PresetEdit::Delete => {
                let p = need()?;
                let at = parsed.presets.iter().position(|q| q.name == p.name).unwrap_or(0);
                // The one after it is shown, else the one before.
                let rest: Vec<&Preset> = parsed.presets.iter().filter(|q| q.name != p.name).collect();
                let next = rest.get(at.min(rest.len().saturating_sub(1))).map(|q| q.name.clone());
                Ok((splice(&p.name, None)?, next))
            }
            PresetEdit::About(about) => {
                let mut p = need()?;
                let about = about.trim();
                preset::check_about(about).map_err(|why| format!("the about {why}"))?;
                p.about = (!about.is_empty()).then(|| about.to_owned());
                Ok((splice(&p.name, Some(&preset::render(&p, ir)))?, Some(p.name)))
            }
            _ => Err("not a change of the text".to_owned()),
        }
    }

    /// Write `text` as the script's, one step of the lens's history, and
    /// select `select`.
    fn preset_write(&mut self, text: String, select: Option<String>) {
        let before = self.rules.text.clone();
        let page = &mut self.game_setup.presets;
        if page.stepped.as_deref() != Some(before.as_str()) {
            // The text changed since the newest step (typed in the Rules
            // lens, or another script): that history is not this text's.
            page.steps = Steps::default();
        }
        page.steps.record(before, &text, None);
        page.stepped = Some(text.clone());
        page.selected = select;
        self.rules.set_text(text);
    }

    /// The form's record read back as the selected preset and spliced into
    /// the text, or why it cannot be: a value no preset line holds is named
    /// rather than dropped.
    fn preset_from_form(&mut self) -> Result<(), String> {
        let p = self.preset_selected().ok_or("no preset is selected")?;
        let parsed = self.presets_parsed().clone();
        let ir = parsed.ir.as_ref().ok_or("the script does not build: fix it in the Rules lens first")?;
        let v = self.presets_editor().current().cloned().ok_or("no preset is open in the form")?;
        let (mut read, lost) = presets_of::preset_of(ir, None, &v, &p.name, p.about.as_deref()).map_err(|e| e.to_string())?;
        if !lost.is_empty() {
            // The form goes back to the text's preset.
            self.game_setup.presets.built = None;
            return Err(format!("a preset cannot hold {}: the change was not made", lost.join(", ")));
        }
        read.about = p.about.clone();
        if read == p {
            // Nothing the text holds changed: the form shows the text again.
            self.game_setup.presets.built = None;
            return Ok(());
        }
        let text = preset::splice(&self.rules.text, &p.name, Some(&preset::render(&read, ir)))
            .ok_or("the script does not parse: fix it in the Rules lens first")?;
        let name = p.name.clone();
        self.preset_write(text, Some(name));
        Ok(())
    }

    /// Runs one edit of the lens. Answers what happened, in words.
    pub fn preset_apply(&mut self, edit: PresetEdit) -> Result<String, String> {
        if !self.rules.opened {
            return Err("no game type is open: open one from Game content".to_owned());
        }
        self.presets_sync();
        match edit {
            PresetEdit::Select(name) => {
                // What is typed is this preset's: it commits before another shows.
                self.presets_flush()?;
                if !self.presets_parsed().presets.iter().any(|p| p.name == name) {
                    return Err(format!("{} has no preset {name:?}: game_type.preset.list lists them", self.rules.title));
                }
                self.game_setup.presets.selected = Some(name.clone());
                self.presets_sync();
                Ok(format!("showing {name}"))
            }
            PresetEdit::Set { id, value } => {
                self.preset_form_ready()?;
                self.presets_editor().set_setting(id, value).map_err(|e| e.to_string())?;
                self.preset_from_form()?;
                Ok("set".into())
            }
            PresetEdit::Option { index, value } => {
                self.preset_form_ready()?;
                let ir = self.presets_parsed().ir.clone().ok_or("the script does not build")?;
                self.presets_editor().set_script_option(&ir, index, value).map_err(|e| e.to_string())?;
                self.preset_from_form()?;
                Ok("set".into())
            }
            PresetEdit::Commit => self.presets_flush().map(|()| "committed".into()),
            PresetEdit::New | PresetEdit::Duplicate | PresetEdit::Rename(_) | PresetEdit::Delete | PresetEdit::About(_) => {
                self.presets_flush()?;
                let (text, select) = self.preset_text(&edit)?;
                let said = match (&edit, &select) {
                    (PresetEdit::Delete, _) => "deleted the preset".to_owned(),
                    (PresetEdit::About(_), _) => "about set".to_owned(),
                    (_, Some(name)) => format!("{name} is the preset shown"),
                    (_, None) => String::new(),
                };
                self.preset_write(text, select);
                self.presets_sync();
                Ok(said)
            }
            PresetEdit::Import(path) => self.preset_import(&path),
            PresetEdit::Export(path) => {
                let (_, text) = self.preset_bundle()?;
                if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                }
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
                Ok(format!("exported {}", path.display()))
            }
            PresetEdit::Playtest => {
                let (file, text) = self.preset_bundle()?;
                let dir = std::env::temp_dir().join("h2studio-presets");
                std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                let path = dir.join(file);
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
                let shown = path.display().to_string();
                crate::api::game_link::launch_variant(self, Some(&shown)).map_err(|e| e.message)?;
                Ok(format!("Launch requested with {shown} (the game starts the round when it answers)"))
            }
        }
    }

    /// The form has the selected preset's record, or why not.
    fn preset_form_ready(&mut self) -> Result<(), String> {
        if let Some(why) = self.presets_parsed().problem.clone() {
            return Err(format!("the script does not build ({why}): fix it in the Rules lens first"));
        }
        if let Some(why) = self.game_setup.presets.refused.clone() {
            return Err(format!("the preset's variant is refused: {why}"));
        }
        if self.presets_editor().current().is_none() {
            return Err("no preset is selected: New makes one".to_owned());
        }
        Ok(())
    }

    /// The selected preset's `.h2variant`: its file name and its text, the
    /// script's source travelling with it. The numbers being typed commit
    /// first.
    pub fn preset_bundle(&mut self) -> Result<(String, String), String> {
        self.presets_flush()?;
        let p = self.preset_selected().ok_or("no preset is selected: New makes one")?;
        let src = self.rules.text.clone();
        let ir = self.presets_parsed().ir.clone().ok_or("the script does not build: fix it in the Rules lens first")?;
        let bundle = presets_of::from_preset(&ir, Some(&src), &p).map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
        Ok((portable::file_name(&bundle.name), text + "\n"))
    }

    /// A `.h2variant` made a preset of this file: the variant's record read
    /// back against this script, under a free name. Refused for a variant
    /// of another game type, naming it.
    fn preset_import(&mut self, path: &Path) -> Result<String, String> {
        self.presets_flush()?;
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let bundle = portable::read(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let v = bundle.variant().map_err(|e| format!("{}: {e}", path.display()))?;
        let carried = bundle.script.as_ref().and_then(|s| s.source.clone());
        let title = self.presets_parsed().ir.as_ref().map(|ir| ir.header.name.clone()).ok_or("the script does not build: fix it in the Rules lens first")?;
        let open = self.rules.text.clone();
        let open_prefix = self.presets_parsed().ir.as_ref().map(crate::app::rules_edit::script_prefix);
        let known = |prefix: &[u8; 8]| -> Option<String> {
            if open_prefix.as_ref() == Some(prefix) {
                return Some(open.clone());
            }
            let label = crate::app::rules_edit::starter_of(*prefix)?;
            crate::app::rules_edit::find_starter(&label).map(|(_, src)| src.to_owned())
        };
        let existing = |name: &str| (name == title).then(|| open.clone());
        let about = (!bundle.description.is_empty()).then_some(bundle.description.as_str());
        let got = presets_of::import(&v, &variants::panel::strip_icon(&bundle.name), about, carried.as_deref(), &known, &existing)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if got.game_type != title {
            return Err(format!(
                "{} is a preset of {}, not {title}: open {} and import it there",
                bundle.name, got.game_type, got.game_type
            ));
        }
        let name = got.preset.clone();
        self.preset_write(got.source, Some(name.clone()));
        self.presets_sync();
        Ok(if got.lost.is_empty() {
            format!("imported {name}")
        } else {
            format!("imported {name}; a preset cannot hold {}", got.lost.join(", "))
        })
    }

    /// Commit every number being typed ([`PresetsPage::drafts`]) as its
    /// setting's value, and the preset back into the text. Each one the
    /// setting cannot take stays, with its text, and the answer names every
    /// one of them; the rest commit.
    pub fn presets_flush(&mut self) -> Result<(), String> {
        if self.game_setup.presets.drafts.is_empty() {
            return Ok(());
        }
        self.presets_sync();
        let drafts = std::mem::take(&mut self.game_setup.presets.drafts);
        let mut kept = BTreeMap::new();
        let mut why = Vec::new();
        let mut changed = false;
        for (id, text) in drafts {
            match self.presets_commit(id, &text) {
                Ok(c) => changed |= c,
                Err(e) => {
                    why.push(e);
                    kept.insert(id, text);
                }
            }
        }
        self.game_setup.presets.drafts = kept;
        if changed && let Err(e) = self.preset_from_form() {
            why.push(e);
        }
        // Back over the change just made, the drafts kept.
        self.presets_sync();
        if why.is_empty() { Ok(()) } else { Err(why.join("; ")) }
    }

    /// One setting's typed text as its value in the form, or why not.
    fn presets_commit(&mut self, id: SettingId, text: &str) -> Result<bool, String> {
        let e = self.presets_editor();
        let title = e.schema().settings.get(&id).map_or_else(|| format!("setting {}", id.0), |d| d.title.to_string());
        let n = draft_value(id, text).map_err(|why| format!("{title}: {why}"))?;
        if e.current().and_then(|v| v.get(id)) == Some(n) {
            return Ok(false);
        }
        e.set_setting(id, n).map_err(|why| format!("{title}: {why}"))?;
        Ok(true)
    }

    /// Drop the numbers being typed: a closed tab's Discard.
    pub fn presets_discard(&mut self) {
        let page = &mut self.game_setup.presets;
        page.drafts.clear();
        page.built = None;
    }

    /// One step of the lens's history (Edit > Undo and Redo with the lens in
    /// front): the text as it was before the step, or after it. Whether
    /// there was one.
    pub fn presets_step(&mut self, undo: bool) -> bool {
        let now = self.rules.text.clone();
        let page = &mut self.game_setup.presets;
        if page.stepped.as_deref() != Some(now.as_str()) {
            return false;
        }
        let Some(text) = page.steps.step(now, undo) else { return false };
        page.stepped = Some(text.clone());
        page.drafts.clear();
        self.rules.set_text(text);
        true
    }

    /// The saved variants of the game's store by name: name, file and game
    /// type (Launch's list).
    pub fn variants_files_typed(&self) -> Vec<(String, PathBuf, GameType)> {
        let dir = self.data_root().join(DIR);
        let Ok(read) = std::fs::read_dir(&dir) else { return Vec::new() };
        let mut out: Vec<(String, PathBuf, GameType)> = read
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == portable::EXTENSION))
            .filter_map(|p| {
                let text = std::fs::read_to_string(&p).ok()?;
                let (v, _) = portable::import(&text).ok()?;
                Some((v.name(), p, v.game_type()))
            })
            .collect();
        out.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        out
    }

    /// The presets as `game_type.preset.list` states them.
    pub fn presets_json(&mut self) -> Value {
        self.presets_sync();
        let list: Vec<Value> = self
            .presets_listed()
            .into_iter()
            .map(|l| json!({"name": l.name, "values": l.values, "about": l.about}))
            .collect();
        let problem = self.presets_parsed().problem.clone();
        let (undo, redo) = self.game_setup.presets.can(&self.rules.text);
        json!({
            "game_type": self.rules.title,
            "presets": list,
            "selected": self.game_setup.presets.selected,
            "problem": problem,
            "dirty": self.rules.dirty(),
            "can_undo": undo,
            "can_redo": redo,
        })
    }

    /// The selected preset's form as `game_type.preset.open` and `.set`
    /// state it: its name, about, values, settings by page and the script's
    /// options; `null` with none selected.
    pub fn preset_form_json(&mut self) -> Value {
        self.presets_sync();
        let Some(p) = self.preset_selected() else { return Value::Null };
        let ir = self.presets_parsed().ir.clone();
        let refused = self.game_setup.presets.refused.clone();
        let drafts = self.game_setup.presets.drafts.clone();
        let defaults = self.preset_defaults().cloned();
        let e = self.presets_editor();
        let Some(v) = e.current() else {
            return json!({"name": p.name, "about": p.about, "values": p.len(), "refused": refused, "pages": [], "options": []});
        };
        let set = preset_setting_ids(&p, v.game_type().engine() as u8);
        let pages: Vec<Value> = e
            .schema()
            .pages_for(v.game_type())
            .iter()
            .map(|page| {
                let settings: Vec<Value> = page
                    .settings
                    .iter()
                    .filter_map(|id| {
                        let def = e.schema().settings.get(id)?;
                        let value = v.get(*id)?;
                        let choices: Vec<Value> = def.choices.iter().map(|c| json!({"value": c.value, "label": c.label})).collect();
                        Some(json!({
                            "id": id.0,
                            "title": def.title,
                            "value": value,
                            "text": e.value_text(*id, value),
                            "set": set.contains(&id.0),
                            "default": defaults.as_ref().and_then(|d| d.get(*id)),
                            "typed": drafts.get(id),
                            "choices": choices,
                        }))
                    })
                    .collect();
                json!({"title": page.title, "settings": settings})
            })
            .collect();
        let options: Vec<Value> = ir
            .as_ref()
            .map(|ir| {
                variants::panel::script_view(ir, v)
                    .options
                    .iter()
                    .map(|o| {
                        let set = p.options.iter().any(|(n, _)| *n == o.name);
                        json!({"index": o.index, "name": o.name, "label": o.label, "value": o.value, "text": o.text(o.value), "default": o.default, "set": set})
                    })
                    .collect()
            })
            .unwrap_or_default();
        json!({
            "name": p.name,
            "about": p.about,
            "values": p.len(),
            "refused": refused,
            "issues": e.issues().iter().map(ToString::to_string).collect::<Vec<_>>(),
            "pages": pages,
            "options": options,
        })
    }
}

/// The rules table's row ([`rules::settings::TABLE`]) that stores record
/// setting `id` on the game type with engine index `carrier`: its kind
/// and named values, what the form shows with no disc.
pub fn table_row(id: SettingId, carrier: u8) -> Option<&'static rules::settings::Row> {
    rules::settings::TABLE.iter().find(|r| r.setting(carrier) == Some(id.0))
}

/// The record settings preset `p` sets on `carrier`, by number: its table
/// rows' and its raw ones.
pub fn preset_setting_ids(p: &rules::preset::Preset, carrier: u8) -> std::collections::BTreeSet<u32> {
    p.settings
        .iter()
        .filter_map(|s| rules::settings::row_at(s.index)?.setting(carrier))
        .chain(p.raw.iter().map(|r| r.setting))
        .collect()
}

/// The values setting `id`'s field in the record holds, `(low, high)`:
/// `None` for a setting the record does not store or any whole number.
pub fn setting_bounds(id: SettingId) -> Option<(i32, i32)> {
    use variants::record::Kind;
    match variants::record::field(id)?.kind {
        Kind::Bit16(_) | Kind::Bit32(_) | Kind::Bool8 => Some((0, 1)),
        Kind::U8 => Some((0, 255)),
        Kind::I16 => Some((i16::MIN.into(), i16::MAX.into())),
        Kind::I32 => None,
    }
}

/// [`setting_bounds`] as the field shows it: `0 or 1`, `0 to 255`.
pub fn bounds_text(id: SettingId) -> String {
    match setting_bounds(id) {
        Some((0, 1)) => "0 or 1".to_owned(),
        Some((lo, hi)) => format!("{lo} to {hi}"),
        None => "a whole number".to_owned(),
    }
}

/// The value typed text gives setting `id`, or why it gives none: not a
/// whole number, or outside what the setting holds.
pub fn draft_value(id: SettingId, text: &str) -> Result<i32, String> {
    let n: i32 = text.trim().parse().map_err(|_| format!("{:?} is not a whole number ({})", text.trim(), bounds_text(id)))?;
    match setting_bounds(id) {
        Some((lo, hi)) if !(lo..=hi).contains(&n) => Err(format!("{n} is not {}", bounds_text(id))),
        _ => Ok(n),
    }
}

/// Why typed text cannot be setting `id`'s value, as its field says it.
pub fn draft_problem(id: SettingId, text: &str) -> Option<String> {
    draft_value(id, text).err()
}

/// A setting no source names: the built-in model's `Setting <n>`. The
/// form does not show these.
pub fn unidentified(id: SettingId, title: &str) -> bool {
    title == format!("Setting {}", id.0)
}

/// A game type's key, as the API names a retail type.
pub fn type_key(t: GameType) -> &'static str {
    match t {
        GameType::Ctf => "ctf",
        GameType::Slayer => "slayer",
        GameType::Oddball => "oddball",
        GameType::King => "king",
        GameType::Juggernaut => "juggernaut",
        GameType::Territories => "territories",
        GameType::Assault => "assault",
        GameType::Script => "script",
        GameType::Other(_) => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::game_setup::game_type::Lens;

    /// Slayer's built-in script with one preset, open on the Presets lens.
    fn slayer_with_pro() -> App {
        let mut app = App::new();
        assert!(app.game_type_open("Slayer (built in)", None, Lens::Presets, false).unwrap());
        let text = format!("{}\npreset \"Pro\" {{\n    about \"Fifty kills.\"\n    score_limit = 50\n}}\n", app.rules.text.trim_end());
        app.rules.set_text(text);
        // Slayer has presets of its own: open the one added.
        app.game_setup.presets.selected = Some("Pro".into());
        app.presets_sync();
        app
    }

    /// Slayer's own presets' names, in the file's order: they come before
    /// any a test adds.
    fn slayers_own() -> Vec<String> {
        let own: Vec<String> = rules::lang::diagnose(rules::builtin::SLAYER).presets.into_iter().map(|p| p.name).collect();
        assert!(!own.is_empty() && !own.iter().any(|n| n == "Pro"), "{own:?}");
        own
    }

    /// Slayer's own presets' names, then `more`.
    fn slayers_and(more: &[&str]) -> Vec<String> {
        slayers_own().into_iter().chain(more.iter().map(|s| s.to_string())).collect()
    }

    /// The record setting the `score_limit` row stores on the open preset's
    /// carrier.
    fn score_limit(app: &mut App) -> SettingId {
        let v = app.presets_editor().current().cloned().expect("the preset's record");
        let (_, row) = rules::settings::named("score_limit").unwrap();
        SettingId(row.setting(v.game_type().engine() as u8).expect("Slayer stores a score limit"))
    }

    /// A setting changed in the form is the preset's line in the source,
    /// one step of the lens's history: Undo puts the text back, Redo again.
    #[test]
    fn a_form_change_is_the_presets_line_and_one_step() {
        let mut app = slayer_with_pro();
        assert_eq!(app.game_setup.presets.selected.as_deref(), Some("Pro"));
        let id = score_limit(&mut app);
        assert_eq!(app.presets_editor().current().unwrap().get(id), Some(50));
        let before = app.rules.text.clone();
        app.preset_apply(PresetEdit::Set { id, value: 30 }).unwrap();
        assert!(app.rules.text.contains("    score_limit = 30\n"), "{}", app.rules.text);
        assert!(app.rules.text.contains("about \"Fifty kills.\""), "the about is kept");
        app.presets_sync();
        assert_eq!(app.presets_editor().current().unwrap().get(id), Some(30), "the form is the text's");
        assert_eq!(app.game_setup.presets.can(&app.rules.text), (true, false));
        assert!(app.presets_step(true));
        assert_eq!(app.rules.text, before);
        assert!(app.presets_step(false));
        assert!(app.rules.text.contains("score_limit = 30"));
        // Typing in the Rules lens ends the lens's history: Undo is the
        // text's own there.
        let typed = format!("{}\n", app.rules.text);
        app.rules.set_text(typed);
        assert_eq!(app.game_setup.presets.can(&app.rules.text), (false, false));
        assert!(!app.presets_step(true));
    }

    /// A number typed and not entered is what Save writes; text that is not
    /// one stays at its field and blocks it.
    #[test]
    fn a_typed_number_commits_and_a_bad_one_waits() {
        let mut app = slayer_with_pro();
        let id = score_limit(&mut app);
        app.game_setup.presets.drafts.insert(id, "40".into());
        assert!(app.game_type_dirty(Lens::Presets));
        app.presets_flush().unwrap();
        assert!(app.game_setup.presets.drafts.is_empty());
        assert!(app.rules.text.contains("score_limit = 40"), "{}", app.rules.text);
        app.game_setup.presets.drafts.insert(id, "4x".into());
        let why = app.presets_flush().unwrap_err();
        assert!(why.contains("not a whole number"), "{why}");
        assert_eq!(app.game_setup.presets.drafts.get(&id).map(String::as_str), Some("4x"));
        assert!(app.preset_bundle().is_err(), "Export waits for the correction");
        app.presets_discard();
        assert!(app.game_setup.presets.drafts.is_empty());
    }

    /// New, Duplicate, Rename and Delete are edits of the source, each
    /// under a free name, and the list follows them.
    #[test]
    fn new_duplicate_rename_and_delete_edit_the_source() {
        let mut app = slayer_with_pro();
        app.preset_apply(PresetEdit::New).unwrap();
        assert_eq!(app.game_setup.presets.selected.as_deref(), Some(NEW_NAME));
        assert!(app.rules.text.contains("preset \"New preset\" {\n}"), "{}", app.rules.text);
        app.preset_apply(PresetEdit::Rename("Quick".into())).unwrap();
        app.preset_apply(PresetEdit::Duplicate).unwrap();
        let names: Vec<String> = app.presets_listed().into_iter().map(|l| l.name).collect();
        assert_eq!(names, slayers_and(&["Pro", "Quick", "Quick 2"]));
        let why = app.preset_apply(PresetEdit::Rename("pro".into())).unwrap_err();
        assert!(why.contains("taken"), "{why}");
        app.preset_apply(PresetEdit::About("Quick, twice.".into())).unwrap();
        assert!(app.rules.text.contains("about \"Quick, twice.\""));
        app.preset_apply(PresetEdit::Delete).unwrap();
        assert_eq!(app.game_setup.presets.selected.as_deref(), Some("Quick"), "the one before shows");
        let names: Vec<String> = app.presets_listed().into_iter().map(|l| l.name).collect();
        assert_eq!(names, slayers_and(&["Pro", "Quick"]));
        assert!(rules::lang::diagnose(&app.rules.text).ir.is_some(), "the file still builds");
    }

    /// Export writes the preset's `.h2variant`; Import makes it a preset of
    /// this file again, with its values.
    #[test]
    fn an_exported_preset_imports_back() {
        let mut app = slayer_with_pro();
        let dir = std::env::temp_dir().join(format!("h2s-presets-{}", std::process::id()));
        let file = dir.join("Pro.h2variant");
        app.preset_apply(PresetEdit::Export(file.clone())).unwrap();
        let bundle = portable::read(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((bundle.name.as_str(), bundle.description.as_str()), ("Pro", "Fifty kills."));
        app.preset_apply(PresetEdit::Delete).unwrap();
        let names: Vec<String> = app.presets_listed().into_iter().map(|l| l.name).collect();
        assert_eq!(names, slayers_own(), "Pro is gone; Slayer's own stay");
        let said = app.preset_apply(PresetEdit::Import(file)).unwrap();
        assert_eq!(said, "imported Pro");
        let p = app.preset_selected().expect("Pro is back");
        assert_eq!(p.about.as_deref(), Some("Fifty kills."));
        let id = score_limit(&mut app);
        assert_eq!(app.presets_editor().current().unwrap().get(id), Some(50));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A source that does not build shows why, and the lens changes
    /// nothing until it does.
    #[test]
    fn a_source_that_does_not_build_says_why_and_edits_nothing() {
        let mut app = slayer_with_pro();
        let broken = app.rules.text.replace("preset \"Pro\" {", "preset \"Pro\" {{");
        app.rules.set_text(broken.clone());
        app.presets_sync();
        let problem = app.presets_parsed().problem.clone().expect("it does not build");
        assert!(problem.starts_with("line "), "{problem}");
        let why = app.preset_apply(PresetEdit::New).unwrap_err();
        assert!(why.contains("does not build"), "{why}");
        assert_eq!(app.rules.text, broken, "nothing was written");
    }
}
