//! The skull set and the campaign that are open (docs/apps/studio/game-setup.md):
//! what would take one's place and waits on its unsaved edits, Save into the
//! package saves go to, and its Undo.

use super::{Resolve, Saved, campaign, skulls};
use crate::app::App;

/// What would take the open skull set's or campaign's place: New, or one
/// saved in a package. With unsaved edits it waits on Save, Discard or
/// Cancel; the one open already is never opened over itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Replace {
    New,
    DuplicateSkulls,
    Open { package: String, path: String },
}

/// How Save treats a different skull set or campaign saved under the open
/// one's file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveAs {
    /// Keep it: save the open one beside it under a free name.
    Copy,
    /// Overwrite it. Only when chosen.
    Replace,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Save the open skull set or campaign (`what`) into the package saves
    /// go to. `how` is the choice made for a different one saved under its
    /// file; without one that one is kept, and this one is not saved.
    pub(in crate::app) fn save_open_one(&mut self, what: Saved, how: Option<SaveAs>) -> Result<(), String> {
        let package = self.save_package(None)?;
        let path = match (what, how) {
            (Saved::Skulls, None) => self.skulls_save(&package),
            (Saved::Skulls, Some(how)) => self.skulls_save_as(&package, how),
            (Saved::Campaign, None) => self.campaign_save(&package),
            (Saved::Campaign, Some(how)) => self.campaign_save_as(&package, how),
            _ => return self.save_setup(what),
        }
        .map_err(|e| e.to_string())?;
        // The page's lists of what its packages hold.
        #[cfg(not(feature = "native"))]
        self.packages_changed();
        self.info(format!("saved {path} in {package}"));
        Ok(())
    }

    /// Whether the open one has a step to undo and one to redo.
    pub(in crate::app) fn open_one_can(&self, what: Saved) -> (bool, bool) {
        let setup = &self.game_setup;
        match what {
            Saved::Skulls => (setup.skulls.steps.can_undo(), setup.skulls.steps.can_redo()),
            Saved::Campaign => (setup.campaign.steps.can_undo(), setup.campaign.steps.can_redo()),
            _ => (false, false),
        }
    }

    /// One step of its edits: false with none that way.
    pub(in crate::app) fn open_one_step(&mut self, what: Saved, undo: bool) -> bool {
        match what {
            Saved::Skulls => self.game_setup.skulls.step(undo),
            Saved::Campaign => self.game_setup.campaign.step(undo),
            _ => false,
        }
    }

    /// Drop its edits: it goes back to what was last opened or saved.
    pub(in crate::app) fn open_one_discard(&mut self, what: Saved) {
        let setup = &mut self.game_setup;
        match what {
            Saved::Skulls => setup.skulls.discard(),
            Saved::Campaign => match setup.campaign.saved.clone() {
                Some((info, missions)) => {
                    setup.campaign.info = info;
                    setup.campaign.missions = missions;
                    setup.campaign.steps = Default::default();
                }
                None => setup.campaign = Default::default(),
            },
            _ => {}
        }
    }

    /// New or a saved skull set in the open one's place. The one open
    /// already is not opened over itself; with unsaved edits the
    /// replacement waits on [`SetupAction::ResolveSkulls`].
    pub(in crate::app) fn skulls_replace(&mut self, next: Replace) -> Result<(), String> {
        let page = &self.game_setup.skulls;
        if let Replace::Open { package, path } = &next
            && page.source.as_ref().is_some_and(|s| s.package == *package && s.path == *path)
        {
            return Ok(());
        }
        if page.dirty() {
            self.game_setup.skulls.pending = Some(next);
            return Ok(());
        }
        self.skulls_replace_now(next)
    }

    fn skulls_replace_now(&mut self, next: Replace) -> Result<(), String> {
        match next {
            Replace::DuplicateSkulls => self.duplicate_skulls(),
            Replace::New => self.game_setup.skulls.apply(skulls::SkullsEdit::New),
            Replace::Open { package, path } => self.skulls_open(&package, &path).map_err(|e| e.to_string()),
        }
    }

    /// The answer to a waiting skull set replacement: Save (a failed save
    /// keeps the set and the question), Discard or Cancel.
    pub(in crate::app) fn skulls_resolve(&mut self, answer: Resolve) -> Result<(), String> {
        let Some(next) = self.game_setup.skulls.pending.take() else { return Ok(()) };
        match answer {
            Resolve::Cancel => Ok(()),
            Resolve::Discard => self.skulls_replace_now(next),
            Resolve::Save => match self.save_setup(Saved::Skulls) {
                Ok(()) => self.skulls_replace_now(next),
                Err(why) => {
                    self.game_setup.skulls.pending = Some(next);
                    Err(format!("Not saved, so the skull set was kept: {why}"))
                }
            },
        }
    }

    /// Why Save cannot work now for the open skull set or campaign, as its
    /// page knows it: a campaign with no mission (with no package chosen it
    /// saves to Unsorted). The question New or another row waits on offers
    /// no Save then: it says why and offers to go back and fix it.
    pub fn setup_save_refusal(&self, what: Saved) -> Option<String> {
        match what {
            Saved::Campaign => self.game_setup.campaign.refusal(),
            _ => None,
        }
    }

    /// New or a saved campaign in the open one's place, as
    /// [`Self::skulls_replace`].
    pub(in crate::app) fn campaign_replace(&mut self, next: Replace) -> Result<(), String> {
        let e = &self.game_setup.campaign;
        if let Replace::Open { package, path } = &next
            && e.source.as_ref().is_some_and(|(p, r)| p == package && r == path)
        {
            return Ok(());
        }
        if e.dirty() {
            self.game_setup.campaign.pending = Some(next);
            return Ok(());
        }
        self.campaign_replace_now(next)
    }

    fn campaign_replace_now(&mut self, next: Replace) -> Result<(), String> {
        match next {
            Replace::DuplicateSkulls => Err("Choose a skull set to duplicate".to_owned()),
            Replace::New => self.game_setup.campaign.apply(campaign::CampaignEdit::New),
            Replace::Open { package, path } => self.campaign_open(&package, &path).map_err(|e| e.to_string()),
        }
    }

    /// The answer to a waiting campaign replacement, as
    /// [`Self::skulls_resolve`].
    pub(in crate::app) fn campaign_resolve(&mut self, answer: Resolve) -> Result<(), String> {
        let Some(next) = self.game_setup.campaign.pending.take() else { return Ok(()) };
        match answer {
            Resolve::Cancel => Ok(()),
            Resolve::Discard => self.campaign_replace_now(next),
            // The page's own reason, before a save is tried.
            Resolve::Save => match self.setup_save_refusal(Saved::Campaign).map_or_else(|| self.save_setup(Saved::Campaign), Err) {
                Ok(()) => self.campaign_replace_now(next),
                Err(why) => {
                    self.game_setup.campaign.pending = Some(next);
                    Err(format!("Not saved, so the campaign was kept: {why}"))
                }
            },
        }
    }
}
