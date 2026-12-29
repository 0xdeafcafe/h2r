//! Save for a map with no home of its own: each kind of edit goes into the
//! package saves go to, in the document that holds it. Both builds of the
//! editor save this way. The page has the level's geometry made into a patch
//! by its disc's worker, so that part says itself when it is in the package
//! (`app/browser/geometry.rs`).

use super::App;
use super::patch_store::package_label;
use super::{edit_lines, edit_target};

/// How the whole map is written, with what no package can hold.
const WHOLE: &str = if cfg!(feature = "native") {
    "Export map... writes it with the whole map"
} else {
    "File > Save patched copy downloads it with the whole map"
};

impl App {
    /// File > Save for a map with no home of its own: the tags' draft is
    /// filed as patches in package `id` (`App::save_tags`), the level
    /// geometry goes in as its map patch (docs/apps/studio/bsp-editing.md,
    /// "Saving") and the placements as its level document
    /// (`App::save_level`), the plants as theirs (`App::save_plants`), the
    /// flocks as theirs (`App::save_creatures`) and the fog as its own
    /// (`App::save_fog`). Events changed on the level are written with their
    /// script (`App::save_events`). The other edits ([`App::edits_beyond_lines`])
    /// are none of these, so Save names them as not saved and
    /// asks the window for Export map... The map counts as saved only when
    /// the package holds every edit: the tag edits counted are those the
    /// package's build receipt applies on the map, not the lines asked for;
    /// a line its guard skips, that is off or misses the map, and a change
    /// no line can say are named as not saved and stay in the draft. Level
    /// geometry that only waits for a person's switch is named so too, and
    /// refuses the save only when it is all there was to save.
    pub(super) fn save_to_edit_target(&mut self, id: &str) {
        let mut held = Vec::new();
        let mut missed = Vec::new();
        let mut elsewhere = Vec::new();
        // The geometry, while the switch that lets it be written is off.
        let mut waits = None;
        let to = package_label(id);
        let map = self.map_of(edit_target::TagsOf::Open).unwrap_or_else(|| "the map".to_owned());
        if !self.edits.uses_target() {
            // A test's document: its changes go to no package.
            if !edit_lines::of_doc(&self.tags).changed.is_empty() {
                missed.push("the tag changes (edits do not go to a package here)".to_owned());
            }
        } else {
            match self.save_tags(edit_target::TagsOf::Open, id, None, None) {
                Ok(r) => {
                    if r.applied > 0 {
                        held.push(edit_target::tag_edits(r.applied));
                    }
                    missed.extend(r.skipped.iter().map(|s| format!("{s} (in {to})")));
                    missed.extend(r.failed.iter().cloned());
                    elsewhere.extend(r.elsewhere.iter().cloned());
                    if let Some(why) = r.needs_export.first() {
                        missed.push(format!("a tag change no edit line can say ({why}): {WHOLE}"));
                        // The map stays unsaved: the whole map is the one
                        // file that holds the change.
                        self.offer_export();
                    }
                }
                Err(e) => missed.push(format!("the tag edits ({e})")),
            }
        }
        // The shapes of a level that was closed are not this one's.
        self.sync_modeling();
        #[cfg(not(feature = "native"))]
        if self.geometry_unsaved() {
            if !self.modeling.session.has_changes() && self.modeling.session.collision_boxes().is_empty() {
                missed.push("the level geometry (it is back as it opened, and the one that was saved stays: take it out on the package's page)".to_owned());
            } else if let Err(e) = self.save_bsp() {
                let why = format!("the level geometry ({e})");
                if e == super::modeling::UNVERIFIED_REFUSAL {
                    waits = Some(why);
                } else {
                    missed.push(why);
                }
            }
        }
        #[cfg(feature = "native")]
        if self.modeling.session.has_changes() || !self.modeling.session.collision_boxes().is_empty() {
            match self.save_bsp(Some(id)) {
                Ok(saved) => held.push(format!("the level geometry ({})", saved.patch.unwrap_or(saved.to))),
                Err(e) if e == super::modeling::UNVERIFIED_REFUSAL => waits = Some(format!("the level geometry ({e})")),
                Err(e) => missed.push(format!("the level geometry ({e})")),
            }
            self.push_geometry_changes();
        }
        if self.edits.uses_target() {
            let (kept, not) = self.save_pictures(id);
            match kept.as_slice() {
                [] => {}
                [one] => held.push(format!("the picture {one}")),
                many => held.push(format!("{} pictures", many.len())),
            }
            missed.extend(not);
        }
        // The desktop's Clip page saves a clip itself.
        #[cfg(not(feature = "native"))]
        {
            let clips = self.clips_unsaved().len();
            let not = self.save_clips(id);
            match clips - not.len() {
                0 => {}
                1 => held.push("a clip".to_owned()),
                many => held.push(format!("{many} clips")),
            }
            missed.extend(not);
        }
        // The desktop's lines are kept by its Save before this one, and a
        // cinematic by the Save of its own page.
        #[cfg(not(feature = "native"))]
        if self.edits.uses_target() {
            let (lines, cinematics) = (self.save_lines(), self.save_cinematics());
            for (kept, not) in [lines, cinematics] {
                held.extend(kept);
                missed.extend(not);
            }
        }
        self.settle_level_home();
        // What the level places of other maps goes in before the level,
        // which names it.
        let brought = if self.level_goes_to_package() {
            self.save_brought(id).unwrap_or_else(|e| {
                missed.push(format!("other maps' things ({e})"));
                None
            })
        } else {
            None
        };
        let level = if self.level_goes_to_package() {
            self.save_level(id).unwrap_or_else(|e| {
                missed.push(e);
                None
            })
        } else {
            None
        };
        let plants = if self.level_goes_to_package() {
            self.save_plants(id).unwrap_or_else(|e| {
                missed.push(e);
                None
            })
        } else {
            None
        };
        // The page writes a level's mist as it is changed (`level_docs`).
        #[cfg(feature = "native")]
        let fog = if self.level_goes_to_package() {
            self.save_fog(id).unwrap_or_else(|e| {
                missed.push(e);
                None
            })
        } else {
            None
        };
        let creatures = if self.level_goes_to_package() {
            self.save_creatures(id).unwrap_or_else(|e| {
                missed.push(e);
                None
            })
        } else {
            None
        };
        // The events are lines of the script, and were changed on the level.
        if self.events_unsaved() {
            match self.save_events(id) {
                Ok(what) => held.push(what),
                Err(why) => missed.push(why),
            }
        }
        let beyond = self.edits_beyond_lines();
        let mut said = Vec::new();
        if !held.is_empty() {
            said.push(format!("saved {} in {to}", held.join(" and ")));
        }
        said.extend(brought);
        said.extend(level);
        said.extend(plants);
        #[cfg(feature = "native")]
        said.extend(fog);
        said.extend(creatures);
        said.extend(elsewhere);
        if let Some(waits) = waits {
            if beyond.is_empty() && missed.is_empty() && !said.is_empty() {
                return self.notice(format!("{}. Not saved: {waits}", said.join("; ")));
            }
            missed.push(waits);
        }
        if beyond.is_empty() && missed.is_empty() {
            #[cfg(feature = "native")]
            self.session.mark_saved();
            // The geometry is saved once its patch is in the package.
            #[cfg(not(feature = "native"))]
            self.session.mark_placed_saved();
            self.play_changes_saved();
            #[cfg(not(feature = "native"))]
            if said.is_empty() && self.geometry_unsaved() {
                // The worker is making its patch, which was said.
                return;
            }
            return self.info(if said.is_empty() {
                format!("{map} has no edits to save")
            } else {
                said.join("; ")
            });
        }
        let mut not = missed;
        if !beyond.is_empty() {
            not.push(format!(
                "{map}'s {}: {to} holds {}, so {WHOLE}",
                beyond.join(", "),
                self.package_holds()
            ));
            self.offer_export();
        }
        let wrote = if said.is_empty() { String::new() } else { format!("{}. ", said.join("; ")) };
        self.error(format!("{wrote}Not saved: {}", not.join("; ")));
    }
}
