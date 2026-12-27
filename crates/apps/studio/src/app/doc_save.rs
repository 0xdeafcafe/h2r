//! Studio's package saves, shared by the document controls and the socket.

use std::path::{Path, PathBuf};

use content::package::{Kind, Maps};

use super::{Action, App, Doc};
use super::anim::DraftPlacement;
use super::package_doc::{self, Refusal};

/// The path a playlist file saved as a new item of a package takes (or its
/// first free `-<n>` sibling).
pub(super) const PLAYLIST_SOURCE: &str = "playlists/multiplayer_hopper.dat";

/// Where the Playlists Save writes ([`App::playlist_save_place`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistPlace {
    pub package: String,
    /// The file in the package.
    pub file: String,
    /// The open file is this item: Save updates it. Else Save adds it as
    /// a new item, a copy of the file it was opened from.
    pub own: bool,
}

impl App {
    pub(crate) fn doc_save_action(&self, doc: Doc) -> Option<Action> {
        Some(match doc {
            Doc::Rules if self.rules_view.enabled && !self.rules_view.model_ready() => return None,
            // The game type page saves the lens in front: its file (Rules,
            // or Presets with the numbers typed there committed first) or
            // its map setup.
            Doc::Rules => match self.game_setup.game_type.lens {
                super::game_setup::game_type::Lens::Rules => Action::SaveRules,
                lens => Action::GameSetup(super::game_setup::SetupAction::SaveLens(lens)),
            },
            Doc::SourceAsset(_) if self.own_picture(doc).is_some() => Action::SavePicture(doc),
            Doc::SourceAsset(_) if self.vr_grip(doc)?.dirty() => Action::SaveVrGrip(doc),
            Doc::Material(id) => Action::Material(super::material::MaterialAction::Save(id)),
            Doc::Sound(id) => Action::Mix(super::mixes::MixAction::Save(id)),
            Doc::Playlists => Action::SaveHopper,
            // UI Screens saves as its inspector's Save does: our screens'
            // files (typed text too), or the map for a retail screen.
            Doc::Ui => {
                let edited = match self.ui_screens.pick.as_ref()? {
                    super::Pick::Native { .. } => self.ui_screens.edit.dirty(),
                    super::Pick::Retail { .. } => self.session.is_dirty(),
                };
                if !edited {
                    return None;
                }
                Action::UiEdit(super::ui_screens::edit::EditAction::Save)
            }
            Doc::Map => Action::Save,
            Doc::Tag(id) => {
                if let Some((tag, doc, placement)) = &self.anim.save_selection
                    && *tag == id
                    && self.clip_in_front()
                    && self.anim_doc_tag(*doc).ok() == Some(id)
                {
                    return Some(Action::SaveAnimation {
                        doc: *doc,
                        placement: placement.clone(),
                    });
                }
                let tag = self.shown_tags().tag(id)?;
                if tag.group.0 == *b"snd!" {
                    let ids = ready_line_ids(self.sound_lines(&tag.name).into_iter());
                    if !ids.is_empty() {
                        return Some(Action::SaveVoiceLines(ids));
                    }
                }
                Action::Save
            }
            Doc::Skulls | Doc::Campaigns => {
                let what = if doc == Doc::Skulls { super::game_setup::Saved::Skulls } else { super::game_setup::Saved::Campaign };
                Action::GameSetup(super::game_setup::SetupAction::Save(what))
            }
            Doc::Voice => {
                let voice = self.voices.doc.as_deref()?;
                // The take in front of the line that is open, when it was said.
                let open = self.voices.new_lines.open.and_then(|id| self.voices.new_lines.draft(id));
                if let Some(d) = open.filter(|d| d.character.as_deref() == Some(voice))
                    && let Some(t) = d.front().filter(|t| t.said.is_some())
                {
                    return Some(Action::KeepNewLine { draft: d.id, take: t.n });
                }
                let batch = &self.voices.batch;
                let ids = ready_line_ids(batch.rows.iter().filter(|r| {
                    r.character.as_deref().unwrap_or(&batch.default_character) == voice
                }));
                if ids.is_empty() {
                    return None;
                }
                Action::SaveVoiceLines(ids)
            }
            Doc::Forge => {
                // A variant saved in the game has no item yet: Save makes it one.
                let open = self.forge_variants.open.as_ref()?;
                if !open.dirty() && open.origin != super::forge_variants::Origin::Store {
                    return None;
                }
                Action::Forge(super::forge_variants::ForgeAction::Save)
            }
            _ => return None,
        })
    }

    pub(crate) fn save_rules_item(&mut self, target: &str) -> Result<PathBuf, Refusal> {
        if !self.rules.opened {
            return Err(Refusal::Refused("no script is open".into()));
        }
        let name = super::rules_edit::script_file_name(&self.rules.save_name());
        let name = if name.contains("..") || name.contains(':') {
            format!("{}.rules", super::edit_target::slug_of(&self.rules.save_name()))
        } else {
            name
        };
        let path = package_doc::put_document(
            &self.data_root(), target, Kind::Rules, self.rules.path.as_deref(),
            &format!("rules/{name}"), self.rules.text.as_bytes(),
        )?;
        self.rules.mark_saved(&path);
        Ok(path)
    }

    pub(crate) fn save_playlist_item(&mut self, target: &str) -> Result<PathBuf, Refusal> {
        let file = self.hoppers.build().map_err(|e| Refusal::Refused(e.to_string()))?;
        let format = self.hoppers.format().expect("built");
        let bytes = hopper_edit::write_file(&file, format).map_err(|e| Refusal::Refused(e.to_string()))?;
        let path = package_doc::put_document(
            &self.data_root(), target, Kind::Playlist, self.playlist_origin(),
            PLAYLIST_SOURCE, &bytes,
        )?;
        self.hoppers.save_map_variants(&path, &bytes).map_err(|e| Refusal::Refused(e.to_string()))?;
        self.hoppers.mark_saved(&path, file);
        Ok(path)
    }

    /// The playlist file Save updates in place when it is an item of the
    /// target: the open `.dat`.
    pub(super) fn playlist_origin(&self) -> Option<&Path> {
        self.hoppers.path().filter(|p| p.extension().is_some_and(|ext| ext == "dat"))
    }

    /// Where the Playlists Save writes ([`Self::save_playlist_item`]), as
    /// the page and the command's text say it: the open file's own item
    /// in the save package (`App::save_package`: the edit target, else
    /// Unsorted), else a new item there; the reason when it cannot take it.
    pub(crate) fn playlist_save_place(&self) -> Result<PlaylistPlace, String> {
        let package = self.patch_package(None);
        let data = self.data_root();
        if package == super::patch_store::SCRATCH && package_doc::read(&data, &package).is_err() {
            // Unsorted is made by the Save that first writes to it.
            return Ok(PlaylistPlace { package, file: PLAYLIST_SOURCE.to_owned(), own: false });
        }
        let place = package_doc::document_place(&data, &package, Kind::Playlist, self.playlist_origin(), PLAYLIST_SOURCE);
        place.map(|(file, own)| PlaylistPlace { package, file, own }).map_err(|e| e.to_string())
    }

    pub(crate) fn save_voice_item(
        &self, target: &str, file: &Path, clip: &str, tag: Option<(&str, Maps)>,
    ) -> Result<PathBuf, String> {
        super::announcer::check_committable(file).map_err(|e| e.to_string())?;
        if tag.is_none() {
            super::announcer::check_clip_id(clip).map_err(|e| e.to_string())?;
        }
        let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        package_doc::put_sound(&self.data_root(), target, clip, tag, &bytes).map_err(|e| e.to_string())
    }

    pub(super) fn save_to_target(&mut self, action: Action) {
        if matches!(action, Action::SaveRules) && self.rules_view.enabled {
            if !self.rules_view.request(super::rules_view::RulesViewCommand::Save) {
                self.error("Rules spike command queue is full");
            }
            return;
        }
        // With no package chosen the save goes to Unsorted; nothing asks.
        let target = match self.save_package(None) {
            Ok(target) => target,
            Err(why) => return self.error(why),
        };
        let result = match action {
            Action::SaveHopper => self.save_playlist_item(&target).map_err(|e| e.to_string()),
            Action::SaveRules => {
                // The numbers typed in the Presets lens are the file's too.
                let result = self.presets_flush().and_then(|()| self.save_rules_item(&target).map_err(|e| e.to_string()));
                // Game content reads its rows from the files again.
                self.game_setup.rows = None;
                if result.is_ok() && self.rules.reload_on_save
                    && let Err(why) = self.rules.queue_reload()
                {
                    self.error(format!("Script not reloaded: {why}"));
                }
                result
            }
            Action::SaveAnimation { doc, placement } => {
                let placement = placement.as_ref().map(DraftPlacement::as_placement).unwrap_or_default();
                match self.anim_save(doc, &target, placement) {
                    Ok(saved) => self.info(format!("saved {} in {target}", saved.source)),
                    Err(super::assets::CopyRefusal::Params(why)
                        | super::assets::CopyRefusal::Refused(why)
                        | super::assets::CopyRefusal::Failed(why)) => self.error(why),
                }
                return;
            }
            Action::SaveVoiceLines(ids) => {
                for (_, result) in self.voice_batch_save(Some(&ids), None, Some(&target)) {
                    match result {
                        Ok(path) => self.info(format!("saved {path}")),
                        Err(why) => self.error(why),
                    }
                }
                return;
            }
            Action::KeepNewLine { draft, take } => {
                match self.new_line_keep(draft, take, None, None, Some(&target)) {
                    Ok(kept) => self.info(format!("kept {} in {target}", kept.tag)),
                    Err(why) => self.error(why),
                }
                return;
            }
            _ => unreachable!("not a package save action"),
        };
        match result {
            Ok(path) => self.info(format!("saved {}", path.display())),
            Err(why) => self.error(why),
        }
    }
}

fn ready_line_ids<'a>(rows: impl Iterator<Item = &'a super::voice_batch::Row>) -> Vec<u64> {
    rows.filter(|row| {
        row.state == super::voice_batch::RowState::Done
            && (row.tag.is_some() || !row.clip.is_empty())
    })
    .map(|row| row.id)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::rules_view::RulesViewCommand;

    #[test]
    fn disposable_rules_save_queues_one_model_request_without_a_package_target() {
        let mut app = App::new();
        app.rules_view.enabled = true;
        app.dispatch(Action::SaveRules);
        assert!(app.edits.picker.is_none());
        assert_eq!(app.rules_view.take_command(), Some(RulesViewCommand::Save));
        assert_eq!(app.rules_view.take_command(), None);
    }
}
