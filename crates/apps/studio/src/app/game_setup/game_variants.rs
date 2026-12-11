//! The Game variants page of Game setup (docs/apps/studio/game-setup.md,
//! "Game variants"): a `.h2variant` made from a game type's settings, as a
//! form. It is the library's `variants::VariantEditor` (the editor the game's
//! own variant screen is modelled on) over the disc's setting definitions:
//! pick a game type or start from a built-in variant, change its settings
//! page by page, name it, and save it as a file of the game's
//! `game-variants` folder. A saved variant plays in Launch
//! (`game.play {mode: "launch", variant}`) and is given to a playlist
//! entry, as `playlist.entry_variant` gives a script's.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use variants::record::SettingId;
use variants::{GameType, VariantEditor, portable};

use super::super::App;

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
    Name(String),
    Undo,
    Redo,
    /// Back to the variant as last opened or saved.
    Revert,
    Close,
    /// The playlist entry the variant is given to: `(playlist, entry)`, as
    /// the Playlists tool counts from 0; `None` clears it.
    Target(Option<(usize, usize)>),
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
    /// The playlist entry the variant is given to (`variants.target`).
    pub target: Option<(usize, usize)>,
    /// The Start from a built-in variant dialog is up (`variants.picker`).
    pub builtin_picker: bool,
    /// The playlist entry dialog is up (`variants.picker`).
    pub entry_picker: bool,
    /// The script reference last read and the starter it names.
    script: Option<([u8; 8], Option<String>)>,
}

impl VariantsPage {
    pub fn editor(&self) -> Option<&VariantEditor> {
        self.editor.as_ref()
    }

    /// The open variant has edits since it was opened or saved. A new
    /// variant nobody has changed has none.
    pub fn dirty(&self) -> bool {
        self.editor.as_ref().is_some_and(VariantEditor::has_changes)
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

    /// Runs one edit of the page.
    pub fn variants_apply(&mut self, edit: VariantsEdit) -> Result<(), String> {
        let done = match edit {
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
                if let Some((p, n)) = at
                    && !self.variants_entries().iter().any(|(hp, _, entries)| *hp == p && entries.iter().any(|(en, _, _)| *en == n))
                {
                    return Err(format!("playlist {} has no entry {}: variants.target lists the entries", p + 1, n + 1));
                }
                self.game_setup.variants.target = at;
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

    /// Writes the open variant to `<data>/game-variants/<name>.h2variant`
    /// and answers the path. Refused with no variant, no name or a setting
    /// the game would reject; a rename leaves the old file beside it.
    pub fn variants_save(&mut self) -> Result<PathBuf, String> {
        let data = self.data_root();
        let e = self.variants_editor();
        let v = e.current().ok_or("no game variant is open")?;
        let name = v.name();
        if name.trim().is_empty() {
            return Err("name the variant first".into());
        }
        if let Some(why) = e.issues().into_iter().find(|i| matches!(i, variants::schema::Issue::Record(_) | variants::schema::Issue::Ours(_))) {
            return Err(format!("not saved: {why}"));
        }
        let text = e.export_current().ok_or("no game variant is open")?;
        let dir = data.join(DIR);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(portable::file_name(&name));
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        self.variants_editor().mark_packaged(path.clone());
        self.game_setup.variants.file = Some(path.clone());
        Ok(path)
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
                let entries = h.records.iter().enumerate().map(|(n, r)| (n, format!("Entry {}", n + 1), r.string.trim().to_owned())).collect();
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
        let e = self.variants_editor();
        let builtins: Vec<Value> =
            e.builtins().iter().enumerate().map(|(i, b)| json!({"index": i, "name": portable_name(&b.name()), "type": type_key(b.game_type())})).collect();
        json!({"open": open, "file": file, "note": self.game_setup.variants.note, "types": types, "builtins": builtins, "files": files})
    }

    /// The playlist entry the variant is given to, and the entries that can
    /// be picked, as `variants.target` states them.
    pub fn variants_target_json(&self) -> Value {
        let entries = self.variants_entries();
        let target = self.game_setup.variants.target.and_then(|(p, n)| {
            let (_, title, list) = entries.iter().find(|(hp, _, _)| *hp == p)?;
            let (_, label, _) = list.iter().find(|(en, _, _)| *en == n)?;
            Some(json!({"playlist": p, "entry": n, "label": format!("{title}, {label}")}))
        });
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

/// A built-in's name without the trailing icon glyph the game's list draws.
fn portable_name(name: &str) -> String {
    variants::panel::strip_icon(name)
}
