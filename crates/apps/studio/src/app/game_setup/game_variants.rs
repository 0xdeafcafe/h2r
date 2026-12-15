//! The Game variants page of Game setup (docs/apps/studio/game-setup.md,
//! "Game variants"): a `.h2variant` made from a game type's settings, as a
//! form. It is the library's `variants::VariantEditor` (the editor the game's
//! own variant screen is modelled on) over the disc's setting definitions:
//! pick a game type or start from a built-in variant, change its settings
//! page by page, name it, and save it as a file of the game's
//! `game-variants` folder. A saved variant plays in Launch
//! (`game.play {mode: "launch", variant}`) and is given to a playlist
//! entry, as `playlist.entry_variant` gives a script's.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use variants::record::SettingId;
use variants::{GameType, VariantEditor, portable};

use super::super::App;
pub use super::super::rules_edit::Resolve;

/// The folder of the data root the game reads `.h2variant` files from
/// (`game_core::game_variants::store::DIR`).
pub const DIR: &str = "game-variants";

/// An edit of the open game variant: what the page's controls send and
/// `variants.set` and `variants.open` make through the same function.
#[derive(Clone, Debug, PartialEq)]
pub enum VariantsEdit {
    /// A new variant of a game type, with its engine's built-in script.
    New(GameType),
    /// A copy of built-in variant `n` of the disc's list, to edit.
    Builtin(usize),
    /// A `.h2variant` file.
    File(PathBuf),
    /// One setting.
    Set { id: SettingId, value: i32 },
    /// Commit the numbers being typed in settings' fields
    /// ([`VariantsPage::drafts`]): Enter, Tab or a click elsewhere.
    Commit,
    Name(String),
    Undo,
    Redo,
    /// Back to the variant as last opened or saved.
    Revert,
    Close,
    /// The playlist entry the variant is given to: `(playlist, entry)`, as
    /// the Playlists tool counts from 0; `None` clears it.
    Target(Option<(usize, usize)>),
    /// A new variant of the script open in the rules editor, every option
    /// at its default (the game type page's Variants lens).
    FromScript,
    /// The answer to an edit waiting on a changed variant: Save, Discard
    /// or Cancel.
    Resolve(Resolve),
    /// A picker's dialog up or down.
    Picker(Picker, bool),
}

/// The page's two dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Picker {
    /// Start from a built-in variant.
    Builtin,
    /// The playlist entry to give the variant to.
    Entry,
}

/// The playlist entry picked for Give to entry: the entry by its identity
/// ([`hopper_edit::model::EditRecord::key`]), so a move, an added or a
/// removed row above it never turns it into another entry.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target {
    /// The playlist file it was picked in.
    file: Option<PathBuf>,
    /// The playlist, by slot.
    playlist: usize,
    /// The entry's key.
    key: u64,
}

/// The page's state. The editor is made when the page is first used, from
/// the open source's setting definitions.
#[derive(Default)]
pub struct VariantsPage {
    editor: Option<VariantEditor>,
    /// What the editor was built without, said to the user.
    pub note: Option<&'static str>,
    /// Built from the disc's definitions rather than the built-in model.
    from_disc: bool,
    /// The file the open variant was opened from or last saved to.
    pub file: Option<PathBuf>,
    /// The playlist entry the variant is given to (`variants.target`), by
    /// the entry's key: [`App::variants_target`] finds its row now, in the
    /// playlist file and playlist it was picked in.
    target: Option<Target>,
    /// The numbers being typed in settings' fields, as typed, one per
    /// setting: committed on Enter, Tab or a click elsewhere, and before
    /// Save, Launch or Give to entry ([`App::variants_flush`]). Text the
    /// setting cannot take ([`draft_problem`]) stays at its own field, with
    /// why, until it is corrected or Escape puts back the value: typing in
    /// another field never drops it, and it blocks those.
    pub drafts: BTreeMap<SettingId, String>,
    /// The Start from a built-in variant dialog is up (`variants.picker`).
    pub builtin_picker: bool,
    /// The playlist entry dialog is up (`variants.picker`).
    pub entry_picker: bool,
    /// An edit that would replace or close a changed variant, waiting on
    /// [`VariantsEdit::Resolve`].
    pub pending: Option<VariantsEdit>,
    /// The script reference last read and the starter it names.
    script: Option<([u8; 8], Option<String>)>,
}

impl VariantsPage {
    pub fn editor(&self) -> Option<&VariantEditor> {
        self.editor.as_ref()
    }

    /// The open variant has edits since it was opened or saved, or a
    /// number typed and not yet committed. A new variant nobody has
    /// changed has none.
    pub fn dirty(&self) -> bool {
        self.editor.as_ref().is_some_and(|e| e.has_changes() || (e.current().is_some() && !self.drafts.is_empty()))
    }

    /// The game types a new variant can be of: keys and labels.
    pub fn types() -> Vec<(&'static str, GameType)> {
        GameType::ALL.iter().map(|t| (type_key(*t), *t)).collect()
    }
}

/// A game type's key, as `variants.open {new}` names it.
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

/// The game type a key names.
pub fn type_of(key: &str) -> Option<GameType> {
    GameType::ALL.into_iter().find(|t| type_key(*t) == key.trim().to_ascii_lowercase())
}

/// An edit that puts another variant in the open one's place, or closes it.
fn replaces(edit: &VariantsEdit) -> bool {
    matches!(
        edit,
        VariantsEdit::New(_) | VariantsEdit::Builtin(_) | VariantsEdit::File(_) | VariantsEdit::FromScript | VariantsEdit::Close
    )
}

impl App {
    /// The editor, made on first use (and again while it was made without
    /// the disc, nothing is open and a source has since opened).
    pub(crate) fn variants_editor(&mut self) -> &mut VariantEditor {
        let page = &self.game_setup.variants;
        let stale = page.editor.as_ref().is_some_and(|e| e.current().is_none()) && !page.from_disc && self.source.is_some();
        if page.editor.is_none() || stale {
            let data = self.data_root();
            let (editor, note) = editor_core::variant_sources::editor(self.source.as_ref(), Some(data.as_path()));
            let page = &mut self.game_setup.variants;
            page.from_disc = self.source.is_some() && note != Some("no disc: using the built-in setting model");
            page.note = note;
            page.editor = Some(editor);
        }
        self.game_setup.variants.editor.as_mut().expect("just made")
    }

    /// Runs one edit of the page. An edit that would replace or close a
    /// changed variant (New, a built-in, a file, a script's, Close) waits
    /// on Save, Discard or Cancel ([`VariantsPage::pending`]); a failed
    /// Save keeps the variant and the question.
    pub fn variants_apply(&mut self, edit: VariantsEdit) -> Result<(), String> {
        if replaces(&edit) && self.game_setup.variants.dirty() {
            self.game_setup.variants.pending = Some(edit);
            return Ok(());
        }
        if let VariantsEdit::Resolve(choice) = edit {
            let Some(next) = self.game_setup.variants.pending.take() else { return Ok(()) };
            return match choice {
                Resolve::Cancel => Ok(()),
                Resolve::Discard => self.variants_apply_now(next),
                Resolve::Save => match self.variants_save() {
                    Ok(_) => self.variants_apply_now(next),
                    Err(why) => {
                        self.game_setup.variants.pending = Some(next);
                        Err(format!("Not saved, so the variant was kept: {why}"))
                    }
                },
            };
        }
        self.variants_apply_now(edit)
    }

    /// Runs one edit now, whatever is unsaved: [`Self::variants_apply`]
    /// after its check, and `variants.open {discard: true}`.
    pub fn variants_apply_now(&mut self, edit: VariantsEdit) -> Result<(), String> {
        // A number half typed goes with the value it was typed over.
        if replaces(&edit) || matches!(edit, VariantsEdit::Undo | VariantsEdit::Redo | VariantsEdit::Revert) {
            self.game_setup.variants.drafts.clear();
        }
        let done = match edit {
            VariantsEdit::Resolve(choice) => return self.variants_apply(VariantsEdit::Resolve(choice)),
            VariantsEdit::Commit => return self.variants_flush(),
            VariantsEdit::FromScript => {
                let ir = rules::compile(&self.rules.text)
                    .map_err(|_| "the script does not build: see Problems in its Script lens".to_owned())?;
                self.variants_editor().new_from_script(&ir, &[]).map_err(|e| e.to_string())?;
                self.game_setup.variants.file = None;
                return Ok(());
            }
            VariantsEdit::New(ty) => {
                self.variants_editor().new_variant(ty);
                self.game_setup.variants.file = None;
                return Ok(());
            }
            VariantsEdit::Builtin(i) => {
                let e = self.variants_editor();
                if i >= e.builtins().len() {
                    return Err(format!("the disc lists {} built-in variants, not {}", e.builtins().len(), i + 1));
                }
                e.open_builtin(i);
                let name = e.suggested_copy_name().to_owned();
                let done = e.copy_builtin(&name);
                self.game_setup.variants.file = None;
                done
            }
            VariantsEdit::File(path) => {
                let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let e = self.variants_editor();
                e.import(&text).map_err(|e| format!("{}: {e}", path.display()))?;
                e.mark_packaged(path.clone());
                self.game_setup.variants.file = Some(path);
                return Ok(());
            }
            VariantsEdit::Set { id, value } => self.variants_editor().set_setting(id, value),
            VariantsEdit::Name(name) => self.variants_editor().set_name(&name),
            VariantsEdit::Undo => {
                self.variants_editor().undo();
                Ok(())
            }
            VariantsEdit::Redo => {
                self.variants_editor().redo();
                Ok(())
            }
            VariantsEdit::Revert => {
                self.variants_editor().revert();
                Ok(())
            }
            VariantsEdit::Close => {
                self.variants_editor().close();
                self.game_setup.variants.file = None;
                Ok(())
            }
            VariantsEdit::Target(at) => {
                let target = match at {
                    Some((p, n)) => {
                        let entries = self.variants_entries();
                        let listed = entries.iter().any(|(hp, _, list)| *hp == p && list.iter().any(|(en, _, _)| *en == n));
                        let key = self.hoppers.hoppers().and_then(|hs| hs.get(p)?.records.get(n)).map(|r| r.key);
                        let (true, Some(key)) = (listed, key) else {
                            return Err(format!("playlist {} has no entry {}: variants.target lists the entries", p + 1, n + 1));
                        };
                        Some(Target { file: self.hoppers.path().map(Path::to_path_buf), playlist: p, key })
                    }
                    None => None,
                };
                self.game_setup.variants.target = target;
                return Ok(());
            }
            VariantsEdit::Picker(which, open) => {
                if which == Picker::Entry && open && self.variants_entries().is_empty() {
                    return Err("Open a playlist file first (Content > Playlists)".into());
                }
                self.variants_editor();
                let page = &mut self.game_setup.variants;
                match which {
                    Picker::Builtin => page.builtin_picker = open,
                    Picker::Entry => page.entry_picker = open,
                }
                return Ok(());
            }
        };
        done.map_err(|e| e.to_string())
    }

    /// Where Save would write the open variant: the file its name gives,
    /// whether a different variant is saved there already (not the file
    /// the open one came from or was saved to), and the free name a copy
    /// would take then. Refused with no variant or no name.
    pub fn variants_destination(&mut self) -> Result<Destination, String> {
        let data = self.data_root();
        let open = self.game_setup.variants.file.clone();
        let v = self.variants_editor().current().ok_or("no game variant is open")?;
        let name = v.name();
        if name.trim().is_empty() {
            return Err("name the variant first".into());
        }
        let dir = data.join(DIR);
        let named = dir.join(portable::file_name(&name));
        let taken = named.exists() && !open.as_deref().is_some_and(|o| same_file(o, &named));
        let copy = taken.then(|| free_name(&dir, &name));
        Ok(Destination { named, taken, copy })
    }

    /// [`Self::variants_save_as`] keeping a different variant saved under
    /// the name: Save, Save and launch, and Save in a waiting question.
    pub fn variants_save(&mut self) -> Result<PathBuf, String> {
        self.variants_save_as(SaveAs::Copy)
    }

    /// Writes the open variant to `<data>/game-variants/<name>.h2variant`
    /// and answers the path. Where a different variant is saved under that
    /// file name (two names can give one file: `A:B` and `A?B`), `Copy`
    /// renames the open one to a free name and writes that file, and only
    /// `Replace` overwrites. Refused, writing nothing, with no variant, no
    /// name or a setting the game would reject; a rename leaves the old
    /// file beside it.
    pub fn variants_save_as(&mut self, how: SaveAs) -> Result<PathBuf, String> {
        self.variants_flush()?;
        let dest = self.variants_destination()?;
        let e = self.variants_editor();
        if let Some(why) = e.issues().into_iter().find(|i| matches!(i, variants::schema::Issue::Record(_) | variants::schema::Issue::Ours(_))) {
            return Err(format!("not saved: {why}"));
        }
        let path = match (dest.copy, how) {
            (Some((path, name)), SaveAs::Copy) => {
                // The name too, so the game's list tells the two apart and
                // the next Save finds this file as the open one's. A name
                // the record refuses writes nothing.
                portable::check_name(&name).map_err(|why| format!("not saved: the copy {name:?}: {why}"))?;
                e.set_name(&name).map_err(|why| format!("not saved: the copy {name:?}: {why}"))?;
                path
            }
            _ => dest.named,
        };
        let text = e.export_current().ok_or("no game variant is open")?;
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        self.variants_editor().mark_packaged(path.clone());
        self.game_setup.variants.file = Some(path.clone());
        Ok(path)
    }

    /// Commit every number being typed ([`VariantsPage::drafts`]) as its
    /// setting's value. Each one the setting cannot take stays, with its
    /// text, and the answer names every one of them; the rest commit.
    pub fn variants_flush(&mut self) -> Result<(), String> {
        let drafts = std::mem::take(&mut self.game_setup.variants.drafts);
        let mut kept = BTreeMap::new();
        let mut why = Vec::new();
        for (id, text) in drafts {
            if let Err(e) = self.variants_commit(id, &text) {
                why.push(e);
                kept.insert(id, text);
            }
        }
        self.game_setup.variants.drafts = kept;
        if why.is_empty() { Ok(()) } else { Err(why.join("; ")) }
    }

    /// One setting's typed text as its value, or why not.
    fn variants_commit(&mut self, id: SettingId, text: &str) -> Result<(), String> {
        let e = self.variants_editor();
        let title = e.schema().settings.get(&id).map_or_else(|| format!("setting {}", id.0), |d| d.title.to_string());
        let n = draft_value(id, text).map_err(|why| format!("{title}: {why}"))?;
        if e.current().and_then(|v| v.get(id)) != Some(n) {
            e.set_setting(id, n).map_err(|why| format!("{title}: {why}"))?;
        }
        Ok(())
    }

    /// Drops the open variant's unsaved work, all of it: the typed numbers,
    /// a waiting question and the edits since it was opened or saved. Every
    /// discard (Close page's Discard and close, the exit's Discard, the
    /// Pending edits list) runs this, so a discarded variant is clean.
    pub fn variants_discard(&mut self) {
        let page = &mut self.game_setup.variants;
        page.drafts.clear();
        page.pending = None;
        if page.editor.as_ref().is_some_and(VariantEditor::has_changes) {
            self.variants_editor().revert();
        }
    }

    /// The playlist entry the variant is given to, as `(playlist, row)`
    /// now: the entry picked, found by its key wherever moves put it, while
    /// the playlist file it was picked in is the one open. Another file, or
    /// the entry gone (removed, its playlist cleared or remade), needs a
    /// fresh pick.
    pub fn variants_target(&self) -> Option<(usize, usize)> {
        let t = self.game_setup.variants.target.as_ref()?;
        if t.file.as_deref() != self.hoppers.path() {
            return None;
        }
        let h = self.hoppers.hoppers()?.get(t.playlist)?;
        if hopper_edit::model::is_unused(h) {
            return None;
        }
        let n = h.records.iter().position(|r| r.key == t.key)?;
        Some((t.playlist, n))
    }

    /// The picked entry as the page and `variants.target` name it: its
    /// playlist, row, map and the variant it carries now.
    pub fn variants_target_label(&self) -> Option<String> {
        let (p, n) = self.variants_target()?;
        let entries = self.variants_entries();
        let (_, title, list) = entries.iter().find(|(hp, _, _)| *hp == p)?;
        let (_, label, what) = list.iter().find(|(en, _, _)| *en == n)?;
        Some(if what.is_empty() { format!("{title}, {label}") } else { format!("{title}, {label} \u{b7} {what}") })
    }

    /// The saved variants by name: name, file and game type.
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

    /// The open playlist file's entries a variant can be given to: each
    /// playlist in use as `(index, title, entries)`, an entry as `(index,
    /// label, what its record says of itself)`. Indexes count from 0, as
    /// [`Self::variants_use`] takes them.
    pub fn variants_entries(&self) -> Vec<(usize, String, Vec<(usize, String, String)>)> {
        let Some(hoppers) = self.hoppers.hoppers() else { return Vec::new() };
        hoppers
            .iter()
            .enumerate()
            .filter(|(_, h)| !hopper_edit::model::is_unused(h))
            .map(|(i, h)| {
                let title = [&h.title, &h.name].into_iter().find(|t| !t.is_empty()).cloned().unwrap_or_else(|| format!("Playlist {}", i + 1));
                // The row, its map and its variant: what tells two entries
                // apart once rows move.
                let catalog = self.hoppers.catalog();
                let entries = h
                    .records
                    .iter()
                    .enumerate()
                    .map(|(n, r)| {
                        let map = catalog.and_then(|c| c.map_by_id(r.id)).map_or_else(|| format!("map {}", r.id), |m| m.name.clone());
                        (n, format!("Entry {} \u{b7} {map}", n + 1), r.string.trim().to_owned())
                    })
                    .collect();
                (i, title, entries)
            })
            .collect()
    }

    /// What the open variant's script is, and the starter that opens it in
    /// the Game types editor when it is one of the editor's own: `None` for
    /// a variant with no script.
    pub fn variants_script(&mut self) -> Option<(String, Option<String>)> {
        let prefix = self.variants_editor().script_prefix()?;
        let page = &mut self.game_setup.variants;
        if page.script.as_ref().map(|(p, _)| *p) != Some(prefix) {
            page.script = Some((prefix, super::super::rules_edit::starter_of(prefix)));
        }
        let starter = page.script.as_ref().and_then(|(_, s)| s.clone());
        let what = match &starter {
            Some(label) => format!("{} \u{b7} rules script", label.split(" (").next().unwrap_or(label)),
            None => "Custom rules script".to_owned(),
        };
        Some((what, starter))
    }

    /// Gives playlist `playlist`'s entry `entry` the open variant, as its
    /// own record (the playlist file holds the record, not a path).
    pub fn variants_use(&mut self, playlist: usize, entry: usize) -> Result<(), String> {
        self.variants_flush()?;
        let mut v = self.variants_editor().current().cloned().ok_or("no game variant is open")?;
        v.set_builtin_flag(false);
        self.perform(super::super::Action::SetEntryVariant(playlist, entry, Box::new(v)), false).map(|_| ()).map_err(|r| r.to_string())
    }

    /// Saves the open variant and starts it in Launch on the open level.
    pub fn variants_launch(&mut self) -> Result<PathBuf, String> {
        let path = self.variants_save()?;
        let shown = path.display().to_string();
        crate::api::game_link::launch_variant(self, Some(&shown)).map_err(|e| e.message)?;
        Ok(path)
    }

    /// The open variant as the API states it, `null` with none open.
    fn variants_open_value(&mut self) -> Value {
        let script = self.variants_script();
        let e = self.variants_editor();
        let Some(v) = e.current() else { return Value::Null };
        let ty = v.game_type();
        let pages: Vec<Value> = e
            .schema()
            .pages_for(ty)
            .iter()
            .map(|p| {
                let settings: Vec<Value> = p
                    .settings
                    .iter()
                    .filter_map(|id| {
                        let def = e.schema().settings.get(id)?;
                        let value = v.get(*id)?;
                        let choices: Vec<Value> =
                            def.choices.iter().map(|c| json!({"value": c.value, "label": c.label, "default": c.default})).collect();
                        Some(json!({"id": id.0, "title": def.title, "help": def.help, "value": value, "text": e.value_text(*id, value), "choices": choices}))
                    })
                    .collect();
                json!({"title": p.title, "settings": settings})
            })
            .collect();
        json!({
            "name": v.name(),
            "type": type_key(ty),
            "script": script.map(|(label, starter)| json!({"label": label, "starter": starter})),
            "dirty": e.has_changes(),
            "can_undo": e.can_undo(),
            "can_redo": e.can_redo(),
            "issues": e.issues().iter().map(ToString::to_string).collect::<Vec<_>>(),
            "pages": pages,
        })
    }

    /// What `variants.open` and `variants.set` answer: the open variant and
    /// its file, not the lists of the page.
    pub fn variants_opened_json(&mut self) -> Value {
        let file = self.game_setup.variants.file.as_deref().map(Path::display).map(|d| d.to_string());
        json!({"open": self.variants_open_value(), "file": file})
    }

    /// The page as the agent API and the window read it.
    pub fn variants_json(&mut self) -> Value {
        let files: Vec<Value> = self
            .variants_files_typed()
            .into_iter()
            .map(|(name, path, ty)| json!({"name": name, "file": path.display().to_string(), "type": type_key(ty)}))
            .collect();
        let types: Vec<Value> =
            VariantsPage::types().into_iter().map(|(key, t)| json!({"key": key, "name": t.label()})).collect();
        let file = self.game_setup.variants.file.as_deref().map(Path::display).map(|d| d.to_string());
        let open = self.variants_open_value();
        let destination = self.variants_destination().ok().map(|d| d.json());
        let pending = self.game_setup.variants.pending.is_some();
        let e = self.variants_editor();
        let builtins: Vec<Value> =
            e.builtins().iter().enumerate().map(|(i, b)| json!({"index": i, "name": portable_name(&b.name()), "type": type_key(b.game_type())})).collect();
        json!({"open": open, "file": file, "destination": destination, "pending": pending, "note": self.game_setup.variants.note, "types": types, "builtins": builtins, "files": files})
    }

    /// The playlist entry the variant is given to, and the entries that can
    /// be picked, as `variants.target` states them.
    pub fn variants_target_json(&self) -> Value {
        let entries = self.variants_entries();
        let target = self
            .variants_target()
            .zip(self.variants_target_label())
            .map(|((p, n), label)| json!({"playlist": p, "entry": n, "label": label}));
        json!({
            "target": target,
            "entries": entries
                .iter()
                .flat_map(|(p, title, list)| list.iter().map(move |(n, label, what)| json!({"playlist": p, "title": title, "entry": n, "label": label, "what": what})))
                .collect::<Vec<_>>(),
        })
    }

    /// The two dialogs as `variants.picker` states them.
    pub fn variants_picker_json(&self) -> Value {
        let page = &self.game_setup.variants;
        json!({"builtin": page.builtin_picker, "entry": page.entry_picker})
    }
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
/// form keeps these under Advanced.
pub fn unidentified(id: SettingId, title: &str) -> bool {
    title == format!("Setting {}", id.0)
}

/// A built-in's name without the trailing icon glyph the game's list draws.
fn portable_name(name: &str) -> String {
    variants::panel::strip_icon(name)
}

/// How Save treats a different variant saved under the open one's file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveAs {
    /// Keep it: save the open one beside it under a free name.
    Copy,
    /// Overwrite it. Only when chosen.
    Replace,
}

/// Where Save would write ([`App::variants_destination`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    /// The file the variant's name gives.
    pub named: PathBuf,
    /// A different variant is saved there.
    pub taken: bool,
    /// When taken: the free file and name a copy takes.
    pub copy: Option<(PathBuf, String)>,
}

impl Destination {
    /// The file a plain Save writes.
    pub fn saves_to(&self) -> &Path {
        self.copy.as_ref().map_or(self.named.as_path(), |(p, _)| p.as_path())
    }

    /// The inspector's Save button: `Save a copy` while a different variant
    /// holds the name, so the button says what it does.
    pub fn save_label(&self) -> &'static str {
        if self.copy.is_some() { "Save a copy" } else { "Save" }
    }

    /// While a different variant holds the name, the inspector's three
    /// lines, each naming its file: the warning, what Save a copy writes,
    /// and the Replace button (which asks before it overwrites).
    pub fn copy_words(&self) -> Option<[String; 3]> {
        let file_of = |p: &Path| p.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let (copy, name) = self.copy.as_ref()?;
        let named = file_of(&self.named);
        Some([
            format!("A different variant is saved as {named}."),
            format!("Save a copy keeps it and saves this one as {name} ({}).", file_of(copy)),
            format!("Replace {named}..."),
        ])
    }

    pub fn json(&self) -> Value {
        json!({
            "file": self.named.display().to_string(),
            "taken": self.taken,
            "copy": self.copy.as_ref().map(|(p, name)| json!({"file": p.display().to_string(), "name": name})),
        })
    }
}

/// The first `<name> 2`, `<name> 3`, ... whose file is free in `dir`. The
/// name is shortened, on a character boundary, to leave the number room in
/// the record's 31 UTF-16 units: a copy of a name at the limit is still a
/// name the record holds, so the copy is told apart from the original.
fn free_name(dir: &Path, name: &str) -> (PathBuf, String) {
    (2..)
        .map(|n| numbered(name, n))
        .map(|name| (dir.join(portable::file_name(&name)), name))
        .find(|(path, _)| !path.exists())
        .expect("some number is free")
}

/// `<name> <n>` within [`variants::record::MAX_NAME_UNITS`].
fn numbered(name: &str, n: u32) -> String {
    let suffix = format!(" {n}");
    let room = variants::record::MAX_NAME_UNITS.saturating_sub(suffix.len());
    let mut base = String::new();
    let mut units = 0;
    for c in name.trim().chars() {
        units += c.len_utf16();
        if units > room {
            break;
        }
        base.push(c);
    }
    format!("{}{suffix}", base.trim_end())
}

/// `a` and `b` are one file: the same inode where both exist (a
/// case-insensitive volume gives one file two spellings), else equal paths.
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(x), Ok(y)) = (std::fs::metadata(a), std::fs::metadata(b)) {
            return x.dev() == y.dev() && x.ino() == y.ino();
        }
    }
    a == b
}
