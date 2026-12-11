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
}

impl VariantsPage {
    pub fn editor(&self) -> Option<&VariantEditor> {
        self.editor.as_ref()
    }

    pub fn dirty(&self) -> bool {
        self.editor.as_ref().is_some_and(VariantEditor::is_dirty)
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

    /// The saved variants: name and file, by name.
    pub fn variants_files(&self) -> Vec<(String, PathBuf)> {
        let dir = self.data_root().join(DIR);
        let Ok(read) = std::fs::read_dir(&dir) else { return Vec::new() };
        let mut out: Vec<(String, PathBuf)> = read
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == portable::EXTENSION))
            .filter_map(|p| {
                let text = std::fs::read_to_string(&p).ok()?;
                let (v, _) = portable::import(&text).ok()?;
                Some((v.name(), p))
            })
            .collect();
        out.sort();
        out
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

    /// The page as the agent API and the window read it.
    pub fn variants_json(&mut self) -> Value {
        let files: Vec<Value> =
            self.variants_files().into_iter().map(|(name, path)| json!({"name": name, "file": path.display().to_string()})).collect();
        let types: Vec<Value> =
            VariantsPage::types().into_iter().map(|(key, t)| json!({"key": key, "name": t.label()})).collect();
        let file = self.game_setup.variants.file.as_deref().map(Path::display).map(|d| d.to_string());
        let e = self.variants_editor();
        let builtins: Vec<Value> =
            e.builtins().iter().enumerate().map(|(i, b)| json!({"index": i, "name": portable_name(&b.name()), "type": type_key(b.game_type())})).collect();
        let open = e.current().map(|v| {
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
                "dirty": e.is_dirty(),
                "can_undo": e.can_undo(),
                "can_redo": e.can_redo(),
                "issues": e.issues().iter().map(ToString::to_string).collect::<Vec<_>>(),
                "pages": pages,
            })
        });
        json!({"open": open, "file": file, "note": self.game_setup.variants.note, "types": types, "builtins": builtins, "files": files})
    }
}

/// A built-in's name without the trailing icon glyph the game's list draws.
fn portable_name(name: &str) -> String {
    variants::panel::strip_icon(name)
}
