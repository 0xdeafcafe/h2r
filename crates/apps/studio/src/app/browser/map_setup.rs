//! What Firefight and Siege ask of the open level, in the browser
//! (docs/apps/studio/game-setup.md): which level takes them, the pane beside
//! its picture, and their Save into the package the page keeps. Save of the
//! skull set and the campaign that are open goes through here too.
//!
//! A map variant names the map it is over by the SHA-256 of the whole map,
//! and the page holds only parts of one. The disc's worker has it, so the
//! first Save on a map asks for the sum and goes on when it comes
//! ([`App::map_summed`]).

use content::package::MapScope;
use content_hash::Sha256;

use super::App;
use super::game_setup::{MapMode, OpenLevel, mode_blocker};
use super::level_tab::LevelTab;
use super::patch_store::package_label;
use super::shell::Doc;
use super::world_tool::WorldTool;
use crate::web::start::Ask;

/// Which setup a Save writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    Skulls,
    Campaign,
    Firefight,
    Siege,
}

impl Saved {
    /// The setup of `mode`.
    pub(super) fn of(mode: MapMode) -> Self {
        match mode {
            MapMode::Firefight => Self::Firefight,
            MapMode::Siege => Self::Siege,
        }
    }

    /// The skull set or the campaign, when `doc` is its page.
    pub(super) fn of_doc(doc: Doc) -> Option<Self> {
        match doc {
            Doc::Skulls => Some(Self::Skulls),
            Doc::Campaigns => Some(Self::Campaign),
            _ => None,
        }
    }

    /// The mode it is a map's setup for.
    fn mode(self) -> Option<MapMode> {
        match self {
            Self::Skulls | Self::Campaign => None,
            Self::Firefight => Some(MapMode::Firefight),
            Self::Siege => Some(MapMode::Siege),
        }
    }
}

/// A map of a disc: which of the discs that were opened, and its file.
type OfDisc = (u32, String);

/// The sum of the map that is open, and the saves that wait for it.
#[derive(Debug, Default)]
pub(super) struct Sums {
    has: Option<(OfDisc, Sha256)>,
    waits: Option<(OfDisc, Vec<Saved>)>,
    /// Forge mode comes on when it is here.
    forge: bool,
}

impl App {
    fn map_of_disc(&self) -> Option<OfDisc> {
        Some((self.start.discs, self.start.file.clone()?))
    }

    /// The SHA-256 of the open map as the disc has it, once it was asked for.
    pub(super) fn map_sum(&self) -> Option<Sha256> {
        let (of, sum) = self.game_setup.sums.has.as_ref()?;
        (self.map_of_disc().as_ref() == Some(of)).then_some(*sum)
    }

    /// The worker's answer for the map `file`: its SHA-256, or why there is
    /// none. What waited for it is saved.
    pub(crate) fn map_summed(&mut self, file: &str, got: Result<String, String>) {
        let Some((of, waits)) = self.game_setup.sums.waits.take() else { return };
        let forge = std::mem::take(&mut self.game_setup.sums.forge);
        let modes = waits.iter().filter_map(|what| what.mode()).map(MapMode::label).collect::<Vec<_>>().join(" and ");
        let sum = got.and_then(|sum| sum.parse::<Sha256>().map_err(|e| e.to_string()));
        let same = of.1 == file && self.map_of_disc().as_ref() == Some(&of);
        let failed = |why: &str| {
            let saves = (!waits.is_empty()).then(|| format!("{modes} on {} was not saved: {why}", of.1));
            saves.into_iter().chain(forge.then(|| format!("Forge did not open on {}: {why}", of.1))).collect::<Vec<_>>()
        };
        match sum {
            _ if !same => failed("another map was opened first").into_iter().for_each(|said| self.error(said)),
            Err(why) => failed(&why).into_iter().for_each(|said| self.error(said)),
            Ok(sum) => {
                self.game_setup.sums.has = Some((of, sum));
                for what in waits {
                    if let Err(why) = self.save_setup(what) {
                        self.error(why);
                    }
                }
                if forge && let Err(why) = self.forge_mode_set(true) {
                    self.error(format!("Forge: {why}"));
                }
            }
        }
    }

    /// Save `what` in the package saves go to: a mode's setup as the open
    /// map's variant.
    pub(super) fn save_setup(&mut self, what: Saved) -> Result<(), String> {
        let Some(mode) = what.mode() else { return self.save_open_one(what, None) };
        if let Some(why) = self.map_mode_blocker() {
            return Err(format!("{}: {why}", mode.label()));
        }
        if self.map_sum().is_none() {
            return self.sum_first(what);
        }
        let package = self.save_package(None)?;
        let saved = match mode {
            MapMode::Firefight => self.firefight_save(&package),
            MapMode::Siege => self.siege_save(&package),
        };
        let path = saved.map_err(|e| e.to_string())?;
        self.packages_changed();
        self.info(format!("Saved {path} in {}, which this browser keeps", package_label(&package)));
        Ok(())
    }

    /// Whether Forge mode has to wait for the open map's sum, by which a
    /// variant names the map it is for. It comes on when the sum is here.
    pub(super) fn forge_sum_first(&mut self) -> Result<bool, String> {
        if self.map_sum().is_some() {
            return Ok(false);
        }
        let of = self.map_of_disc().filter(|_| self.opened_package().is_none()).ok_or("A variant is of a level as the disc has it, and this one was built here")?;
        self.game_setup.sums.forge = true;
        if self.game_setup.sums.waits.as_ref().is_some_and(|(waited, _)| *waited == of) {
            return Ok(true);
        }
        self.info(format!("Reading {} whole, once: a Forge variant names the map it is for by its sum. Forge opens after", of.1));
        self.game_setup.sums.waits = Some((of, Vec::new()));
        self.start.ask(Ask::Sum);
        Ok(true)
    }

    /// Ask for the open map's sum, and save `what` when it is here.
    fn sum_first(&mut self, what: Saved) -> Result<(), String> {
        let of = self.map_of_disc().ok_or("no map of a disc is open")?;
        if let Some((waited, list)) = &mut self.game_setup.sums.waits
            && *waited == of
        {
            if !list.contains(&what) {
                list.push(what);
            }
            return Ok(());
        }
        self.info(format!("Reading {} whole, once: a setup names the map it is for by its sum", of.1));
        self.game_setup.sums.waits = Some((of, vec![what]));
        self.start.ask(Ask::Sum);
        Ok(())
    }

    /// Why no map mode's editor can open on the open level now.
    pub fn map_mode_blocker(&mut self) -> Option<&'static str> {
        let level = match self.map_class {
            None => OpenLevel::None,
            Some(MapScope::Multiplayer) => OpenLevel::Multiplayer,
            Some(MapScope::Campaign) => OpenLevel::Campaign,
            Some(_) => OpenLevel::Other,
        };
        mode_blocker(level).or_else(|| (!self.session.is_open()).then_some("The map is still opening"))
    }

    /// The level in front, with `mode`'s places in its picture and its pane
    /// beside it.
    pub(super) fn open_map_mode(&mut self, mode: MapMode) -> Result<(), String> {
        if let Some(why) = self.map_mode_blocker() {
            return Err(format!("{}: {why}", mode.label()));
        }
        self.choose_level_tab(mode.tab());
        Ok(())
    }

    /// Test the setup as it is.
    pub(super) fn playtest_map_mode(&mut self, mode: MapMode) -> Result<String, String> {
        if let Some(why) = self.map_mode_blocker() {
            return Err(format!("{}: {why}", mode.label()));
        }
        match mode {
            MapMode::Firefight => self.firefight_playtest().map_err(|why| format!("Test my waves: {why}")),
            MapMode::Siege => match self.siege_walk() {
                Ok(true) => Ok("Walk phases: the attackers took every phase and the goal".into()),
                Ok(false) => Err("Walk phases: the walk did not end in the attackers' win: The last walk says where it stopped".into()),
                Err(why) => Err(format!("Walk phases: {why}")),
            },
        }
    }

    /// Bring `mode`'s pane to the level, or put it away. A tool with a place
    /// of its own there is let go of first.
    pub(super) fn show_mode(&mut self, mode: Option<MapMode>) {
        if mode.is_some()
            && LevelTab::of_tool(self.world_tool()) != LevelTab::Outliner
            && let Err(why) = self.take_world_tool(WorldTool::Select)
        {
            return self.info(why);
        }
        self.game_setup.shown = mode;
    }

    /// The modes whose setup of the open map differs from what is saved.
    pub(crate) fn modes_unsaved(&self) -> Vec<MapMode> {
        let open = self.session.map_name();
        let (firefight, siege) = (&self.game_setup.firefight, &self.game_setup.siege);
        let here = |map: &Option<String>| map.is_some() && map.as_deref() == open;
        let all = [
            (here(&firefight.map) && self.firefight_dirty(), MapMode::Firefight),
            (here(&siege.map) && siege.dirty(), MapMode::Siege),
        ];
        all.into_iter().filter_map(|(dirty, mode)| dirty.then_some(mode)).collect()
    }

    /// The level goes, or another one is open: its setup goes with it. The
    /// same map read again keeps it.
    pub(super) fn forget_setup(&mut self) {
        let open = self.session.map_name().map(str::to_owned);
        if self.game_setup.firefight.map != open {
            self.game_setup.firefight = Default::default();
        }
        if self.game_setup.siege.map != open {
            self.game_setup.siege = Default::default();
        }
        if open.is_none() {
            self.game_setup.shown = None;
        }
        // What Forge mode showed went with the level. The variant is open
        // still, with its edits.
        self.forge_mode = Default::default();
        self.forge_variants.armed = None;
    }
}
