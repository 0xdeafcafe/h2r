//! What was changed during play (docs/apps/studio/studio-flow.md, "What was
//! changed during play"): the steps the open level had while a game ran, a
//! row each in the Changes pane, to be kept or put back one by one.
//!
//! Every document of the level numbers its steps on one counter
//! ([`super::map_undo`]), so [`play_changes::Rounds`] says which steps are of
//! play from the counter alone. Placements and tags are put back by a step of
//! their own, which Undo takes like any other. The other documents keep
//! whole states, so the newest of their steps is undone, and Redo brings it
//! back.
use std::borrow::Cow;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use map::TagId;
use play_changes::{Rounds, Step};
use scenario_edit::edit::Reach;
use scenario_edit::{BlockKind, layout};
use serde_json::{Value, json};

use super::map_undo::Stack;
use super::modeling::ModelAction;
use super::step_words::{capital, spoken};
use super::{App, Doc, tag_api};
use crate::play::sync;
#[cfg(feature = "native")]
use crate::play::warm::PlayState;

/// The document a step is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Of {
    Map(Stack),
    /// The open meshes'.
    Mesh,
}

/// What steps changed, by where that is now: what the game's own word on a
/// change is told by.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Reached {
    level: Vec<Reach>,
    /// Each tag with the addresses written; `None` for a step over several.
    tags: Vec<(Option<TagId>, Vec<(u32, u32)>)>,
    mesh: bool,
}

/// One change made during play.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlayChange {
    /// The number of its first step.
    pub(crate) id: u64,
    pub(crate) name: String,
    /// Its steps, the newest first.
    steps: Vec<(Of, u64)>,
    /// Why it can't be put back now.
    pub(crate) off: Option<String>,
    /// Undo alone takes it: Redo brings it back.
    pub(crate) redo: bool,
    pub(crate) reached: Reached,
}

impl PlayChange {
    pub(crate) fn has(&self, serial: u64) -> bool {
        self.steps.iter().any(|(_, step)| *step == serial)
    }

    /// What opens the one thing it changed.
    pub(crate) fn go(&self) -> Option<Value> {
        match (&self.reached.level[..], &self.reached.tags[..]) {
            ([level], []) => match level.rows[..] {
                [(kind, index, _)] => Some(json!({"block": tag_api::block_name(kind), "index": index})),
                _ => None,
            },
            ([], [(Some(tag), _)]) => Some(json!({"tag": tag.0})),
            _ => None,
        }
    }

    /// The numbers of its steps, the newest first.
    pub(crate) fn serials(&self) -> impl Iterator<Item = u64> {
        self.steps.iter().map(|(_, serial)| *serial)
    }
}

/// The rows, as they were last made.
#[derive(Clone, Debug, Default)]
pub(crate) struct Listed {
    /// The newest first.
    pub(crate) rows: Arc<[PlayChange]>,
    /// What the level's other unsaved steps changed.
    pub(crate) beside: Arc<Reached>,
    /// The level has unsaved steps that no row is of.
    pub(crate) others: bool,
    /// Every change of the sky is one of the rows.
    pub(crate) sky: bool,
}

impl Listed {
    pub(crate) fn has(&self, serial: u64) -> bool {
        self.rows.iter().any(|row| row.has(serial))
    }
}

#[derive(Debug, Default)]
pub(crate) struct PlayChanges {
    rounds: Rounds,
    /// The sky had unsaved changes before the first round.
    sky_before: bool,
    listed: Option<(u64, Listed)>,
}

impl App {
    /// The level is being played: by the game Studio started, one it is
    /// paired with, or a device's. One that only stands still behind the
    /// World is not.
    #[cfg(feature = "native")]
    pub(crate) fn plays_now(&self) -> bool {
        let pairing = &self.pairing;
        let guest = || pairing.link.as_ref().is_some_and(|link| link.paired && link.own.is_none());
        self.devices.target_live().is_some() || !pairing.held && (pairing.play_state == PlayState::Playing || guest())
    }

    /// The level is being played, by the page's game. A tag that is tried in
    /// the range is not the level.
    #[cfg(not(feature = "native"))]
    pub(crate) fn plays_now(&self) -> bool {
        self.pairing.game.running() && self.pairing.game.trial().is_none()
    }

    /// Marks where a round starts and ends. Called every frame, and as an
    /// agent asks.
    pub(crate) fn follow_play(&mut self) {
        let (level, plays) = (self.session.world_rev(), self.session.is_open() && self.plays_now());
        let newest = self.step_clock_now();
        let first = !self.play_changes.rounds.any();
        if self.play_changes.rounds.follow(level, plays, newest) {
            self.play_changes.sky_before = self.pairing.environment.dirty() || !first && self.play_changes.sky_before;
            // A drag that goes on over the start is two changes.
            self.session.seal();
            self.tags.seal();
        }
    }

    /// The level was saved: what was changed is kept.
    pub(crate) fn play_changes_saved(&mut self) {
        let newest = self.step_clock_now();
        self.play_changes.rounds.saved(newest);
        self.play_changes.listed = None;
    }

    /// What was changed during play, and is neither kept nor put back.
    pub(crate) fn during_play(&mut self) -> Listed {
        if !self.play_changes.rounds.any() {
            return Listed::default();
        }
        let key = self.play_key();
        if let Some((_, listed)) = self.play_changes.listed.as_ref().filter(|(made, _)| *made == key) {
            return listed.clone();
        }
        let listed = self.list_play();
        self.play_changes.listed = Some((key, listed.clone()));
        listed
    }

    /// What the rows are made from, as one number.
    fn play_key(&self) -> u64 {
        let mut key = DefaultHasher::new();
        self.each_step(&mut |of, serial, label| {
            (of, serial, label, self.play_changes.rounds.has(serial)).hash(&mut key);
        });
        self.put_back_pairs().hash(&mut key);
        self.session.step_refusal(true).hash(&mut key);
        self.session.saved_step().hash(&mut key);
        key.finish()
    }

    fn put_back_pairs(&self) -> Vec<(u64, u64)> {
        self.session.put_back_steps().chain(self.tags.put_back_steps()).collect()
    }

    /// Every step of the level that stands, whichever tool is in hand: each
    /// document's newest first.
    fn each_step<'a>(&'a self, step: &mut dyn FnMut(Of, u64, Cow<'a, str>)) {
        let mut of = |stack, steps: &mut dyn Iterator<Item = (u64, Cow<'a, str>)>| steps.for_each(|(serial, label)| step(Of::Map(stack), serial, label));
        of(Stack::Placements, &mut self.session.steps(true, 0).map(|(serial, label)| (serial, spoken(label))));
        of(Stack::Tags, &mut self.tags.steps_in_turn(true, 0).map(|(serial, label)| (serial, label.into())));
        of(Stack::Events, &mut self.events_steps(true).map(|(serial, label)| (serial, label.into())));
        #[cfg(feature = "native")]
        of(Stack::Structures, &mut self.structures_steps(true).map(|(serial, label)| (serial, label.into())));
        of(Stack::Environment, &mut self.environment_list(true, 0).map(|(serial, label)| (serial, label.into())));
        of(Stack::Water, &mut self.water.in_turn(true, 0).map(|(serial, label)| (serial, label.into())));
        of(Stack::Ground, &mut self.terrain.sheet().into_iter().flat_map(|sheet| sheet.in_turn(true, 0)).map(|(serial, label)| (serial, label.into())));
        #[cfg(feature = "native")]
        of(Stack::Pictures, &mut self.pictures_steps(true).map(|(serial, count, _)| {
            (serial, if count == 1 { "recolour a picture".into() } else { format!("recolour {count} pictures").into() })
        }));
        of(Stack::Picture, &mut self.picture_steps(true).map(|(serial, label)| (serial, label.into())));
        for (serial, tag, does) in self.textures.painted_alone() {
            step(Of::Map(Stack::Painted(tag)), serial, does.into());
        }
        for (serial, does) in self.modeling.session.steps(true) {
            step(Of::Mesh, serial, does.into());
        }
    }

    /// The steps of one document, the newest first.
    fn steps_of_play(&self, wanted: Of) -> Vec<(u64, String)> {
        let mut out = Vec::new();
        self.each_step(&mut |of, serial, label| {
            if of == wanted {
                out.push((serial, label.into_owned()));
            }
        });
        out
    }

    fn list_play(&self) -> Listed {
        let mut steps = Vec::new();
        self.each_step(&mut |doc, serial, label| steps.push(Step { serial, doc, label: label.into_owned() }));
        let all: Vec<(Of, u64)> = steps.iter().map(|step| (step.doc, step.serial)).collect();
        #[cfg(feature = "native")]
        let pictures: Vec<(u64, u64)> = self.pictures_steps(true).filter_map(|(serial, _, with)| Some((serial, with?))).collect();
        #[cfg(not(feature = "native"))]
        let pictures: Vec<(u64, u64)> = Vec::new();
        let goes_with = |serial| {
            if let Some(group) = self.together.of(serial) {
                return Some((group.steps.clone(), group.label.clone()));
            }
            // Colours and pictures that were changed together.
            let (picture, colours) = pictures.iter().copied().find(|(picture, colours)| [*picture, *colours].contains(&serial))?;
            let label = steps.iter().find(|step| step.serial == colours)?.label.clone();
            Some((vec![picture, colours], label))
        };
        let put_back = self.put_back_pairs();
        let rows = play_changes::rows(steps.clone(), &put_back, |serial| self.play_changes.rounds.has(serial), goes_with);
        let rows: Arc<[PlayChange]> = rows.into_iter().map(|row| {
            let reached = self.reached(&row.steps);
            PlayChange {
                id: row.id,
                name: self.play_name(&row.label, &reached),
                off: self.play_refusal(&row.steps),
                redo: self.ways(&row.steps).iter().all(|(_, _, own)| !own),
                reached,
                steps: row.steps,
            }
        }).collect();
        let gone = |serial: u64| put_back.iter().any(|(step, by)| [*step, *by].contains(&serial));
        let saved = self.session.saved_step();
        let unsaved = |of: Of, serial: u64| match of {
            Of::Map(Stack::Placements) => serial > saved,
            Of::Map(Stack::Tags) => self.tags.step_unsaved(serial),
            _ => false,
        };
        let mut sky = !self.play_changes.sky_before && rows.iter().any(|row| row.steps.iter().any(|(of, _)| *of == Of::Map(Stack::Environment)));
        let beside: Vec<(Of, u64)> = all.into_iter()
            .filter(|(_, serial)| !gone(*serial) && !rows.iter().any(|row| row.has(*serial)))
            .inspect(|(of, _)| sky &= *of != Of::Map(Stack::Environment))
            .filter(|(of, serial)| unsaved(*of, *serial))
            .collect();
        Listed { others: !beside.is_empty(), beside: Arc::new(self.reached(&beside)), sky, rows }
    }

    fn reached(&self, steps: &[(Of, u64)]) -> Reached {
        let mut out = Reached::default();
        for (of, serial) in steps {
            match of {
                Of::Map(Stack::Placements) => out.level.extend(self.session.step_reach(*serial)),
                Of::Map(Stack::Tags) => out.tags.extend(self.tags.step_reach(*serial)),
                Of::Mesh => out.mesh = true,
                Of::Map(_) => {}
            }
        }
        out
    }

    /// What a row says: the thing that was changed, where it is one, and
    /// what was done.
    fn play_name(&self, label: &str, reached: &Reached) -> String {
        let label = capital(label);
        let thing = match (&reached.level[..], &reached.tags[..]) {
            ([level], []) => match level.rows[..] {
                [(kind, index, Some(_))] => self.session.scenario().map(|level| tag_api::placement_label(level, kind, index)),
                _ => None,
            },
            ([], [(Some(tag), _)]) => Some(self.doc_title(Doc::Tag(*tag))),
            _ => None,
        };
        match thing.filter(|thing| !thing.is_empty() && !label.contains(thing.as_str())) {
            Some(thing) => format!("{thing} \u{b7} {label}"),
            None => label,
        }
    }

    /// Whether step `serial` is put back by a step of its own, and not by
    /// Undo.
    fn has_own_way(&self, of: Of, serial: u64) -> bool {
        match of {
            Of::Map(Stack::Placements) => !self.is_script_rename(serial),
            Of::Map(Stack::Tags) => self.tags.puts_back(serial) && !self.textures.carries(serial),
            _ => false,
        }
    }

    /// `steps`, and whether each has a step of its own. One of a document
    /// that has not leaves the document's others to Undo as well.
    fn ways(&self, steps: &[(Of, u64)]) -> Vec<(Of, u64, bool)> {
        let own = |of: Of| steps.iter().filter(|(other, _)| *other == of).all(|(of, serial)| self.has_own_way(*of, *serial));
        steps.iter().map(|(of, serial)| (*of, *serial, own(*of))).collect()
    }

    /// Why the change of `steps`, the newest first, can't be put back now.
    fn play_refusal(&self, steps: &[(Of, u64)]) -> Option<String> {
        let mut seen: Vec<Of> = Vec::new();
        for (of, serial, own) in self.ways(steps) {
            // The older ones of a document follow the newest.
            if !seen.contains(&of) {
                seen.push(of);
                if let Some(why) = self.step_off(of, serial, own) {
                    return Some(why);
                }
            }
        }
        None
    }

    fn step_off(&self, of: Of, serial: u64, own: bool) -> Option<String> {
        match of {
            Of::Map(Stack::Placements) if own => return self.session.put_back_refusal(serial),
            Of::Map(Stack::Tags) => return self.tags.put_back_refusal(serial).or_else(|| self.carried_refusal(serial, true)),
            Of::Map(Stack::Placements) => {
                if let Some(why) = self.session.step_refusal(true) {
                    return Some(why);
                }
            }
            Of::Mesh => {
                if let Some(why) = self.carried_refusal(serial, true) {
                    return Some(why);
                }
            }
            Of::Map(_) => {}
        }
        match self.steps_of_play(of).first() {
            Some((top, _)) if *top == serial => None,
            Some((_, label)) => Some(format!("A later change is on top of it ({label}): put that back first")),
            None => Some("It is not one of the level's changes any more".into()),
        }
    }

    /// Keeps change `id`, or all of them: they are unsaved edits like any
    /// other. How many were kept.
    pub(crate) fn keep_played(&mut self, id: Option<u64>) -> usize {
        let rows = self.during_play().rows;
        let kept: Vec<_> = rows.iter().filter(|row| id.is_none_or(|id| row.id == id)).collect();
        self.play_changes.rounds.keep(kept.iter().flat_map(|row| row.serials()));
        self.play_changes.listed = None;
        kept.len()
    }

    /// Puts change `id` back, here and so in the game. Its name.
    pub(crate) fn put_back_played(&mut self, id: u64) -> Result<String, String> {
        self.sync_tags();
        let row = self.during_play().rows.iter().find(|row| row.id == id).cloned().ok_or("That change is not in the list any more")?;
        self.put_back_row(&row)?;
        self.info(format!("Put back: {}", row.name));
        Ok(row.name)
    }

    /// Puts every change back, as one step of Undo. How many were, and those
    /// that could not be, each with why.
    pub(crate) fn put_back_all_played(&mut self) -> (usize, Vec<(String, String)>) {
        self.sync_tags();
        let rows = self.during_play().rows;
        let (since, mut back, mut failed) = (self.step_clock_now(), 0, Vec::new());
        // What Undo alone takes goes last: a step made after would leave
        // Redo nothing to bring back.
        let (own, undone): (Vec<_>, Vec<_>) = rows.iter().partition(|row| self.ways(&row.steps).iter().all(|(_, _, own)| *own));
        for row in own.into_iter().chain(undone) {
            match self.put_back_row(row) {
                Ok(()) => back += 1,
                Err(why) => failed.push((row.name.clone(), why)),
            }
        }
        if back > 1 {
            self.keep_together(since, format!("put back {back} changes made during play"));
        }
        if back > 0 {
            self.info(format!("Put back {back} of {} changes made during play", rows.len()));
        }
        for (name, why) in &failed {
            self.error(format!("{name}: {why}"));
        }
        (back, failed)
    }

    /// All of a change or none of it.
    fn put_back_row(&mut self, row: &PlayChange) -> Result<(), String> {
        let since = self.step_clock_now();
        let label = format!("put back \u{201c}{}\u{201d}", row.name);
        let (own, undone): (Vec<_>, Vec<_>) = self.ways(&row.steps).into_iter().partition(|(_, _, own)| *own);
        let trial = (row.steps.len() > 1).then(|| (self.tags.try_out(), self.session.try_out()));
        let mut taken = Vec::new();
        let result = own.iter().try_for_each(|(of, serial, _)| match of {
            Of::Map(Stack::Placements) => self.session.put_back(*serial, label.clone()).map(drop),
            _ => self.tags.put_back(*serial, label.clone()).map(drop),
        });
        let result = result.and_then(|()| undone.iter().try_for_each(|(of, serial, _)| {
            self.undo_played(*of, *serial)?;
            taken.push((*of, *serial));
            Ok(())
        }));
        if let Err(why) = result {
            for (of, serial) in taken.into_iter().rev() {
                self.step_played(of, serial, false);
            }
            if let Some((tags, placed)) = trial {
                self.tags.take_back_tried(tags);
                if let Some(placed) = placed {
                    self.session.take_back(placed).map_err(|e| format!("{why}. What was put back already stays: {e}"))?;
                }
            }
            self.push_tag_patches();
            return Err(why);
        }
        self.push_tag_patches();
        if own.len() > 1 {
            self.keep_together(since, label);
        }
        Ok(())
    }

    /// Step `serial` back as Undo does it, once it is its document's newest.
    fn undo_played(&mut self, of: Of, serial: u64) -> Result<(), String> {
        if let Some(why) = self.step_off(of, serial, false) {
            return Err(why);
        }
        self.step_played(of, serial, true);
        if self.steps_of_play(of).iter().any(|(step, _)| *step == serial) {
            // The log says why.
            return Err(self.log().last().map_or_else(|| "It could not be undone".to_owned(), |line| line.status.text().to_owned()));
        }
        Ok(())
    }

    fn step_played(&mut self, of: Of, serial: u64, undo: bool) {
        match of {
            Of::Map(stack) => {
                self.map_step_of(stack, serial, undo);
            }
            Of::Mesh => self.run_model(if undo { ModelAction::Undo } else { ModelAction::Redo }),
        }
    }
}

impl Reached {
    /// Whether what the game says of `change`, a row of what it holds or
    /// waits for, is of these steps.
    pub(crate) fn holds(&self, app: &App, change: &Value) -> bool {
        let path = change["path"].as_str().unwrap_or_default();
        if change["doc"] == "geometry" {
            return self.mesh;
        }
        if change["target"]["block"].is_string()
            && let Some((kind, index)) = tag_api::placement_at(app, &change["target"])
        {
            let field = change["field"].as_str();
            return self.level.iter().any(|level| {
                let of = |(k, i, f): &(BlockKind, usize, Option<&str>)| (*k, *i) == (kind, index) && (f.is_none() || field.is_none() || *f == field);
                level.rows.iter().any(of) || level.blocks.contains(&kind)
            });
        }
        if self.level.iter().any(|level| level_path(level, path)) {
            return true;
        }
        let tag = tag_api::lookup(&app.tags, &change["tag"]).ok();
        match change["at"].as_u64().and_then(|at| u32::try_from(at).ok()) {
            Some(at) => self.tags.iter().any(|(_, ranges)| ranges.iter().any(|(from, len)| (*from..from.saturating_add((*len).max(1))).contains(&at))),
            None => tag.is_some() && self.tags.iter().any(|(of, _)| *of == tag),
        }
    }
}

/// Whether the game's `path` into the level's tag is something `level` has.
fn level_path(level: &Reach, path: &str) -> bool {
    let named = match path {
        "fog" => level.fog,
        "the level's flocks" => level.flocks,
        _ => false,
    };
    named
        || level.blocks.iter().any(|kind| {
            let def = layout::block(*kind);
            path == format!("{kind:?}") || path.starts_with(&format!("+{:#x}/{:#x}[", def.offset, def.stride))
        })
        || level.rows.iter().any(|(kind, index, field)| {
            let def = layout::block(*kind);
            match field.and_then(|field| def.field(field)) {
                Some(field) => sync::path(*kind, *index, field) == path,
                None => path.starts_with(&format!("+{:#x}/{:#x}[{index}]", def.offset, def.stride)),
            }
        })
}

#[cfg(test)]
#[path = "play_changes_tests.rs"]
mod tests;
