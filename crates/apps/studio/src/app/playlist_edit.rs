//! One edit of the open playlists, which the Playlists page and
//! `playlist.*` calls share, and what is said of a playlist in words
//! (docs/apps/studio/design/playlists.md). What serves them on Live is
//! `app/playlist_live.rs`, h2studio's alone.

use hopper_edit::choices::variant_label;
use hopper_edit::map_variants::{self, MapVariantChoice, level_name};
use hopper_edit::model::{self, EditHopper, MAX_WEIGHT};
use hopper_edit::players::Players;
use hopper_edit::presets::{self, PRESETS};
use live_proto::hopper::defaults;
use live_proto::hopper::{MAX_DESCRIPTION, MAX_RECORDS, MAX_TITLE};
use variants::GameVariant;

use super::App;

/// One playlist edit, applied to the working copy as one undo step. The
/// playlist table's row buttons and weight drags, and `playlist.*` calls,
/// are these.
#[derive(Clone, Debug, PartialEq)]
pub enum PlaylistEdit {
    Title {
        playlist: usize,
        text: String,
    },
    Description {
        playlist: usize,
        text: String,
    },
    /// An entry's weight, 1..=[`MAX_WEIGHT`].
    Weight {
        playlist: usize,
        entry: usize,
        weight: u32,
    },
    /// Move an entry to a new position.
    Move {
        playlist: usize,
        entry: usize,
        to: usize,
    },
    Duplicate {
        playlist: usize,
        entry: usize,
    },
    Remove {
        playlist: usize,
        entry: usize,
    },
    /// The Forge map variant an entry plays its map as
    /// (`app/playlist_variants.rs`); `None` for the map plain.
    MapVariant {
        playlist: usize,
        entry: usize,
        variant: Option<MapVariantChoice>,
    },
    /// Add an entry: the last one's game type, on `map` when it is given
    /// (a map id), else on the last one's too.
    Add {
        playlist: usize,
        map: Option<u32>,
    },
    /// The level an entry is played on, by map id. Another level drops the
    /// entry's map variant.
    Map {
        playlist: usize,
        entry: usize,
        map: u32,
    },
    /// How many play it ([`hopper_edit::players`]).
    Players {
        playlist: usize,
        players: Players,
    },
    /// Fill the playlist from a preset ([`App::playlist_preset`]).
    Preset {
        playlist: usize,
        /// The preset, and what of it could not be used, for the receipt.
        from: String,
        filled: Box<EditHopper>,
    },
    /// Make the playlist one of a template's kind
    /// ([`live_proto::hopper::defaults::templates`], by default playlist
    /// id): an unused slot becomes a playlist with one entry; a playlist
    /// keeps its text and entries.
    Kind {
        playlist: usize,
        template: u32,
    },
    /// Make the playlist an unused slot.
    Clear {
        playlist: usize,
    },
    /// Take back a Clear before the file is saved: the playlist as it was.
    Restore {
        playlist: usize,
    },
}

impl PlaylistEdit {
    pub fn playlist(&self) -> usize {
        match self {
            PlaylistEdit::Title { playlist, .. }
            | PlaylistEdit::Description { playlist, .. }
            | PlaylistEdit::Weight { playlist, .. }
            | PlaylistEdit::Move { playlist, .. }
            | PlaylistEdit::Duplicate { playlist, .. }
            | PlaylistEdit::Remove { playlist, .. }
            | PlaylistEdit::MapVariant { playlist, .. }
            | PlaylistEdit::Add { playlist, .. }
            | PlaylistEdit::Map { playlist, .. }
            | PlaylistEdit::Players { playlist, .. }
            | PlaylistEdit::Preset { playlist, .. }
            | PlaylistEdit::Kind { playlist, .. }
            | PlaylistEdit::Clear { playlist }
            | PlaylistEdit::Restore { playlist } => *playlist,
        }
    }

    /// What the edit did, as its receipt says it, the playlist by name
    /// (`title`, as the list shows it): "Rumble Pit: removed when the
    /// file is saved".
    pub fn receipt(&self, title: &str) -> String {
        let what = match self {
            PlaylistEdit::Title { .. } => "title set".to_owned(),
            PlaylistEdit::Description { .. } => "description set".to_owned(),
            PlaylistEdit::Weight { entry, weight, .. } => format!("entry {} weight {weight}", entry + 1),
            PlaylistEdit::Move { entry, to, .. } => format!("entry {} moved to row {}", entry + 1, to + 1),
            PlaylistEdit::Duplicate { entry, .. } => format!("entry {} copied", entry + 1),
            PlaylistEdit::Remove { entry, .. } => format!("entry {} removed", entry + 1),
            PlaylistEdit::MapVariant { entry, variant: Some(v), .. } => {
                format!("entry {} plays the map variant {}", entry + 1, v.name)
            }
            PlaylistEdit::MapVariant { entry, variant: None, .. } => {
                format!("entry {} plays its map with no map variant", entry + 1)
            }
            PlaylistEdit::Add { map: None, .. } => "entry added".to_owned(),
            PlaylistEdit::Add { map: Some(map), .. } => format!("entry added on {}", level_name(*map)),
            PlaylistEdit::Map { entry, map, .. } => format!("entry {} is on {}", entry + 1, level_name(*map)),
            PlaylistEdit::Players { players, .. } => players.words(),
            PlaylistEdit::Preset { from, .. } => format!("filled from {from}"),
            PlaylistEdit::Kind { .. } => "kind set".to_owned(),
            PlaylistEdit::Clear { .. } => {
                "removed when the file is saved (Undo removal on its page, or Edit > Undo, brings it back)".to_owned()
            }
            PlaylistEdit::Restore { .. } => "brought back".to_owned(),
        };
        format!("{title}: {what}")
    }

    /// Why the edit's text does not fit its field, before anything is
    /// applied: a title or description longer than the file holds is
    /// refused whole, never cut short behind the caller's back.
    pub fn text_refusal(&self) -> Option<String> {
        match self {
            PlaylistEdit::Title { text, .. } => too_long("title", text, MAX_TITLE),
            PlaylistEdit::Description { text, .. } => too_long("description", text, MAX_DESCRIPTION),
            _ => None,
        }
    }

    /// Applies the edit to its playlist, after checking it.
    pub fn apply(&self, hoppers: &mut [EditHopper]) -> Result<(), String> {
        let n = hoppers.len();
        let h = hoppers
            .get_mut(self.playlist())
            .ok_or_else(|| format!("no playlist {} (1..{n})", self.playlist() + 1))?;
        self.apply_to(h)
    }

    /// Applies the edit to `h`, which must be its playlist.
    pub fn apply_to(&self, h: &mut EditHopper) -> Result<(), String> {
        let len = h.records.len();
        let entry_ok = |e: usize| {
            if e < len {
                Ok(())
            } else {
                Err(format!("no entry {} (the playlist has {len})", e + 1))
            }
        };
        if let Some(why) = self.text_refusal() {
            return Err(why);
        }
        let done = match self {
            PlaylistEdit::Title { text, .. } => {
                h.title = text.clone();
                true
            }
            PlaylistEdit::Description { text, .. } => {
                h.description = text.clone();
                true
            }
            PlaylistEdit::Weight { entry, weight, .. } => {
                entry_ok(*entry)?;
                if !(1..=MAX_WEIGHT).contains(weight) {
                    return Err(format!("a weight is 1..={MAX_WEIGHT}, not {weight}"));
                }
                h.records[*entry].dwords[0] = *weight;
                true
            }
            PlaylistEdit::Move { entry, to, .. } => {
                entry_ok(*entry)?;
                entry_ok(*to)?;
                model::move_record_to(h, *entry, *to)
            }
            PlaylistEdit::Duplicate { entry, .. } => {
                entry_ok(*entry)?;
                if len >= MAX_RECORDS {
                    return Err(format!("a playlist holds at most {MAX_RECORDS} entries"));
                }
                model::duplicate_record(h, *entry)
            }
            PlaylistEdit::Remove { entry, .. } => {
                entry_ok(*entry)?;
                model::remove_record(h, *entry)
            }
            PlaylistEdit::MapVariant { entry, variant, .. } => {
                entry_ok(*entry)?;
                hopper_edit::map_variants::set(&mut h.records[*entry], variant.as_ref())
                    .map_err(|why| format!("entry {}: {why}", entry + 1))?;
                true
            }
            PlaylistEdit::Add { map, .. } => {
                if len >= MAX_RECORDS {
                    return Err(format!("a playlist holds at most {MAX_RECORDS} entries"));
                }
                map.map_or(Ok(()), level_ok)?;
                let added = model::add_record(h);
                if let (Some(map), Some(last)) = (map, h.records.last_mut()) {
                    hopper_edit::map_variants::set_map(last, *map);
                }
                added
            }
            PlaylistEdit::Map { entry, map, .. } => {
                entry_ok(*entry)?;
                level_ok(*map)?;
                hopper_edit::map_variants::set_map(&mut h.records[*entry], *map);
                true
            }
            PlaylistEdit::Players { players, .. } => {
                hopper_edit::players::set(h, *players)?;
                true
            }
            PlaylistEdit::Preset { filled, .. } => {
                if model::is_unused(h) {
                    return Err("this slot is unused: make it a playlist first".into());
                }
                *h = (**filled).clone();
                true
            }
            PlaylistEdit::Kind { template, .. } => {
                if defaults::template(*template).is_none() {
                    return Err(format!("no playlist template {template}"));
                }
                model::create_playlist(h, *template)
            }
            PlaylistEdit::Clear { .. } => {
                model::clear_playlist(h);
                true
            }
            PlaylistEdit::Restore { .. } => {
                if !model::restore_playlist(h) {
                    return Err("the playlist is not removed: there is nothing to bring back".into());
                }
                true
            }
        };
        if done || matches!(self, PlaylistEdit::Move { entry, to, .. } if entry == to) {
            Ok(())
        } else {
            Err("the playlist refused the edit".into())
        }
    }
}

fn level_ok(map: u32) -> Result<(), String> {
    if map_variants::levels().any(|(id, _)| id == map) {
        Ok(())
    } else {
        Err(format!("no multiplayer level has the map id {map}"))
    }
}

/// Why `text` does not fit a playlist `field` of `max` UTF-8 bytes, with
/// the text it would fit as: `None` when it fits. Bytes, not characters:
/// an accented letter takes two, so the limit can come before `max`
/// visible characters.
pub fn too_long(field: &str, text: &str, max: usize) -> Option<String> {
    (text.len() > max).then(|| {
        format!(
            "the {field} is {} bytes and holds {max} (UTF-8 bytes; some characters take two or more): shorten it, for example to {:?}",
            text.len(),
            model::clip(text, max)
        )
    })
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The edit that fills playlist `playlist` from the preset `key`: its
    /// title, words, sizes and the games of it that can be used here.
    pub fn playlist_preset(&self, playlist: usize, key: &str) -> Result<PlaylistEdit, String> {
        let preset = PRESETS.iter().find(|p| p.key == key).ok_or_else(|| format!("no preset {key} (playlist.list lists them)"))?;
        let (Some(hoppers), Some(baseline)) = (self.hoppers.hoppers(), self.hoppers.baseline()) else {
            return Err("no playlist file is open".into());
        };
        let found = presets::resolve(preset, self.hoppers.catalog(), baseline);
        let gone = found.games.iter().filter(|g| g.missing.is_some()).count();
        if found.records.is_empty() {
            let why = found.games.iter().find_map(|g| g.missing.clone()).unwrap_or_default();
            return Err(format!("None of {}'s games can be used here: {why}", preset.label));
        }
        let from = match gone {
            0 => preset.label.to_owned(),
            1 => format!("{}, without 1 game that can't be used here", preset.label),
            n => format!("{}, without {n} games that can't be used here", preset.label),
        };
        let h = hoppers.get(playlist).ok_or_else(|| format!("no playlist {}", playlist + 1))?;
        Ok(PlaylistEdit::Preset { playlist, from, filled: Box::new(presets::apply(h, &found)) })
    }

    /// Make `edit`, as one undo step.
    pub(super) fn edit_playlist(&mut self, edit: PlaylistEdit) {
        if !self.hoppers.is_open() {
            return self.error("no playlist file is open");
        }
        // The playlist by name as it was before the edit: a removal's
        // receipt still names what it removed.
        let title = self.hoppers.hoppers().and_then(|hs| hs.get(edit.playlist())).map(playlist_title).unwrap_or_default();
        let r = self.hoppers.edit_with(|hs, _| (edit.apply(hs), None));
        self.hoppers.seal();
        match r {
            Some(Ok(())) => self.info(edit.receipt(&title)),
            Some(Err(e)) => self.error(e),
            None => self.error("no playlist file is open"),
        }
    }

    /// Give entry `entry` of playlist `playlist` the game variant `v`.
    pub(super) fn give_entry_variant(&mut self, playlist: usize, entry: usize, v: &GameVariant) {
        match self.hoppers.set_entry_variant(playlist, entry, v) {
            Ok(()) => {
                let title = self.hoppers.hoppers().map(|hs| playlist_title(&hs[playlist])).unwrap_or_default();
                self.info(format!("{title}: entry {} plays {}", entry + 1, game_name(v)));
            }
            Err(err) => self.error(format!("entry {}: {err}", entry + 1)),
        }
    }

    /// One step of the open playlists. The receipt names the change and the
    /// playlist ("Undid Description change in Rumble Pit"), read from the
    /// step itself, and that playlist comes forward. False with none that way.
    pub(super) fn step_playlists(&mut self, undo: bool) -> bool {
        let before = self.hoppers.hoppers().map(<[_]>::to_vec);
        let done = if undo { self.hoppers.undo() } else { self.hoppers.redo() };
        if done {
            let change = before.zip(self.hoppers.hoppers()).and_then(|(b, a)| playlist_change(&b, a));
            let verb = if undo { "Undid" } else { "Redid" };
            match change {
                Some((i, what)) => {
                    self.hopper_selected = i;
                    self.info(format!("{verb} {what}"));
                }
                None => self.info(format!("{verb} a step past the save")),
            }
        }
        done
    }
}

/// A playlist by name as the list shows it: its title, else its raw name,
/// else its number.
pub fn playlist_title(h: &EditHopper) -> String {
    [&h.title, &h.name].into_iter().find(|t| !t.is_empty()).cloned().unwrap_or_else(|| format!("Playlist {}", h.index + 1))
}

/// What one playlist undo or redo step changed, between the working copy
/// `before` and `after` it: the first playlist that differs and the change
/// in words ("Description change in Rumble Pit"), for the receipt and to
/// bring that playlist forward. `None` when no playlist differs (a step
/// past a save).
pub fn playlist_change(before: &[EditHopper], after: &[EditHopper]) -> Option<(usize, String)> {
    let (i, (b, a)) = before.iter().zip(after).enumerate().find(|(_, (b, a))| b != a)?;
    let name = if model::is_unused(a) && !a.clear { playlist_title(b) } else { playlist_title(a) };
    let what = if b.clear != a.clear {
        if a.clear { "removal of" } else { "return of" }
    } else if b.template != a.template || b.hopper_type != a.hopper_type {
        "kind change of"
    } else if b.ranges != a.ranges {
        "player count change of"
    } else if b.title != a.title {
        "Title change in"
    } else if b.description != a.description {
        "Description change in"
    } else if b.records.len() != a.records.len() {
        if a.records.len() > b.records.len() { "entry added to" } else { "entry removed from" }
    } else if b.records.iter().map(|r| r.key).ne(a.records.iter().map(|r| r.key)) {
        "entry move in"
    } else if b.records != a.records {
        "entry change in"
    } else {
        "change to"
    };
    Some((i, format!("{what} {name}")))
}

/// What a game type is called: its name, else its kind.
pub fn game_name(v: &GameVariant) -> String {
    let label = variant_label(v);
    match label.split_once(" - ") {
        Some(("(unnamed)", kind)) => kind.to_owned(),
        Some((name, _)) => name.to_owned(),
        None => label,
    }
}
