//! The game type page in the browser: one script open, its Save into the
//! package the page keeps, and a `.rules` file of the visitor's own
//! (docs/apps/studio/design/game-types.md). What is open stays while maps
//! come and go.

use std::path::{Path, PathBuf};

use content::package::{Kind, Maps};
use hostfs::{self as fs, PathExt};

use super::App;
use super::game_setup::game_type::{GameTypePage, Lens};
use super::game_setup::presets::{PresetEdit, PresetsPage};
use super::game_setup::firefight::{FirefightEdit, FirefightTool};
use super::game_setup::siege::{SiegeEdit, SiegeTool};
use super::game_setup::campaign::{CampaignEdit, CampaignEditor};
use super::game_setup::skulls::{SkullsEdit, SkullsPage};
use super::game_setup::{MapMode, Replace, Resolve, SaveAs, Saved, game_content};
use super::map_setup::Sums;
use super::package_doc::{self, Refusal};
use super::patch_store::package_label;
use super::rules_edit::{EXTENSION, Replacement};
use super::shell::{Doc, Page};

/// Where a script of the visitor's own is while it is open. It is not one of
/// the files the page keeps: Save makes a copy that is.
const OPENED: &str = "/opened";

/// Said of a script that is to go into a game.
pub(super) const NO_GAME: &str = "Not in the browser: a page cannot start the game or reach one that runs";

/// The page's part of the native build's game setup.
#[derive(Default)]
pub struct GameSetup {
    pub skulls: SkullsPage,
    pub campaign: CampaignEditor,
    /// Skull sets and campaigns written so far.
    pub written: u64,
    pub game_type: GameTypePage,
    pub presets: PresetsPage,
    pub firefight: FirefightTool,
    pub siege: SiegeTool,
    /// The mode whose places are beside the level's picture.
    pub shown: Option<MapMode>,
    pub(super) sums: Sums,
    /// What the list of game types is found by, and which of it is picked.
    pub content_query: String,
    pub(crate) objects: game_content::ObjectSelection,
    pub content_origin: Option<game_content::Origin>,
    pub content_selected: Option<String>,
    /// Its rows, and what the packages were when they were read
    /// (`package_set::Cache::rev`).
    pub rows: Option<Vec<game_content::Row>>,
    pub(super) rows_rev: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SetupAction {
    Skulls(SkullsEdit),
    Campaign(CampaignEdit),
    /// Start a separate copy of the current set.
    DuplicateSkulls,
    /// Open a skull set or a campaign saved in a package.
    OpenSkulls { package: String, path: String },
    OpenCampaign { package: String, path: String },
    /// Save one whose file holds a different one, as chosen.
    SaveAs(Saved, SaveAs),
    /// The answer to what waits on the open one's unsaved edits.
    ResolveSkulls(Resolve),
    ResolveCampaign(Resolve),
    /// Open the level of mission n of the open campaign.
    PlayMission(usize),
    /// Show a lens of the game type page.
    Lens(Lens),
    /// An edit of the open game type's presets.
    Preset(PresetEdit),
    Firefight(FirefightEdit),
    Siege(SiegeEdit),
    /// The Siege tool's Plan from map, with the layout recipe's defaults.
    PlanSiege,
    /// Save the skull set, the campaign or a setup of the open level into the
    /// package saves go to.
    Save(Saved),
    /// Show a mode's places beside the level's picture.
    OpenMode(MapMode),
    /// Test the setup as it is ([`MapMode::playtest_note`]).
    Playtest(MapMode),
    /// The game types of one place alone, or all.
    ContentOrigin(Option<game_content::Origin>),
    /// Read them again.
    ContentRefresh,
    /// Run a row's action ([`App::game_content_open`]).
    ContentOpen { id: String, act: game_content::RowAction },
    /// Open a row on one of its presets ([`App::game_content_preset`]).
    ContentPreset { id: String, preset: String },
}

impl App {
    pub(super) fn run_game_setup(&mut self, action: SetupAction) {
        let done = match action {
            SetupAction::Skulls(SkullsEdit::New) => self.skulls_replace(Replace::New),
            SetupAction::Campaign(CampaignEdit::New) => self.campaign_replace(Replace::New),
            SetupAction::DuplicateSkulls => self.skulls_replace(Replace::DuplicateSkulls),
            SetupAction::Skulls(edit) => self.game_setup.skulls.apply(edit),
            SetupAction::Campaign(edit) => self.game_setup.campaign.apply(edit),
            SetupAction::OpenSkulls { package, path } => self.skulls_replace(Replace::Open { package, path }),
            SetupAction::OpenCampaign { package, path } => self.campaign_replace(Replace::Open { package, path }),
            SetupAction::SaveAs(what, how) => self.save_open_one(what, Some(how)),
            SetupAction::ResolveSkulls(answer) => self.skulls_resolve(answer),
            SetupAction::ResolveCampaign(answer) => self.campaign_resolve(answer),
            SetupAction::PlayMission(n) => self.campaign_play(n).map(|played| self.info(format!("Opening {}", played.mission.map))),
            SetupAction::Lens(lens) => {
                self.game_type_lens(lens);
                Ok(())
            }
            SetupAction::Preset(edit) => self.preset_apply(edit).map(|_| ()),
            SetupAction::Firefight(edit) => self.firefight_edit(edit),
            SetupAction::Siege(edit) => self.siege_tool().apply(edit),
            SetupAction::PlanSiege => self.siege_plan(&forge_doc::siege_layout::Recipe::default()),
            SetupAction::Save(what) => self.save_setup(what),
            SetupAction::OpenMode(mode) => self.open_map_mode(mode),
            SetupAction::Playtest(mode) => self.playtest_map_mode(mode).map(|said| self.info(said)),
            SetupAction::ContentOrigin(origin) => {
                self.game_setup.objects.show = Some(false);
                self.game_setup.content_origin = origin;
                Ok(())
            }
            SetupAction::ContentRefresh => {
                self.game_setup.rows = None;
                Ok(())
            }
            SetupAction::ContentOpen { id, act } => self.game_content_open(&id, act, None, false).map(|said| self.info(said)),
            SetupAction::ContentPreset { id, preset } => self.game_content_preset(&id, &preset).map(|said| self.info(said)),
        };
        if let Err(why) = done {
            self.error(why);
        }
    }

    /// The script is in front.
    pub(crate) fn script_in_front(&self) -> bool {
        self.front_page() == Page::Doc(Doc::Rules)
    }

    /// The skull set or the campaign, while its page is in front.
    pub(crate) fn setup_in_front(&self) -> Option<Saved> {
        match self.front_page() {
            Page::Doc(doc) => Saved::of_doc(doc),
            _ => None,
        }
    }

    /// One step of the open skull set or campaign.
    pub(super) fn step_setup(&mut self, what: Saved, undo: bool) {
        if !self.open_one_step(what, undo) {
            self.edit_nothing(undo);
        }
    }

    pub(crate) fn game_paired(&self) -> bool {
        false
    }

    /// Why `doc` cannot be seen in the game.
    pub(crate) fn in_game_off(&self, _doc: Doc) -> Option<String> {
        Some(NO_GAME.to_owned())
    }

    /// The asset a document is of. The page has no index of them.
    pub fn doc_asset(&self, _doc: Doc) -> Option<String> {
        None
    }

    /// The scripts the page keeps, by their files.
    pub(crate) fn kept_scripts(&self) -> Vec<PathBuf> {
        let Ok(dir) = package_doc::local_dir(&self.data_root(), &self.patch_package(None)) else { return Vec::new() };
        let files = fs::read_dir(dir.join("rules")).into_iter().flatten().flatten().map(|e| e.path());
        let mut out: Vec<PathBuf> = files.filter(|p| p.extension().is_some_and(|e| e == EXTENSION)).collect();
        out.sort();
        out
    }

    /// Opens the script of the visitor's own whose file is `name` and holds
    /// `bytes`, once the one here has nothing to lose.
    pub(crate) fn open_script(&mut self, name: &str, bytes: &[u8]) {
        if let Err(why) = self.script_came(name, bytes) {
            self.error(why);
        }
    }

    fn script_came(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let text = std::str::from_utf8(bytes).map_err(|_| format!("{name}: this is not a script"))?;
        let file = Path::new(name).file_name().ok_or_else(|| format!("{name}: a file with no name"))?;
        let path = Path::new(OPENED).join(file);
        let wrote = fs::create_dir_all(OPENED).and_then(|()| fs::write(&path, text));
        wrote.map_err(|e| format!("{name}: {e}"))?;
        if self.rules_replace(Replacement::Path(path))? {
            self.sync_tool_tabs(true);
            self.info(format!("Opened {name}"));
        }
        Ok(())
    }

    /// Whether the file `name` is a game variant.
    pub(crate) fn takes_variant(name: &str) -> bool {
        Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case(variants::portable::EXTENSION))
    }

    /// Makes the game variant `name`, a file of the visitor's own that holds
    /// `bytes`, a preset of the script that is open, and shows it. With the
    /// playlists in front it is one their maps can be given.
    pub(crate) fn variant_came(&mut self, name: &str, bytes: &[u8]) {
        if self.playlists_in_front() {
            let took = std::str::from_utf8(bytes).map_err(|_| format!("{name}: this is not a game variant")).and_then(|text| self.game_type_came(name, text));
            return match took {
                Ok(said) => self.info(said),
                Err(why) => self.error(why),
            };
        }
        let took = if self.rules.opened {
            std::str::from_utf8(bytes).map_err(|_| format!("{name}: this is not a game variant")).and_then(|text| self.preset_take(name, text))
        } else {
            Err(format!("{name} is a preset of a game type. Open that game type first"))
        };
        match took {
            Ok(said) => {
                self.info(said);
                self.game_type_lens(Lens::Presets);
            }
            Err(why) => self.error(why),
        }
    }

    /// Saves the script into `target`: over its own file when it is of that
    /// package, else as a new one, whose name no other has.
    pub(crate) fn save_rules_item(&mut self, target: &str) -> Result<PathBuf, Refusal> {
        if !self.rules.opened {
            return Err(Refusal::Refused("no script is open".into()));
        }
        if self.rules.text.trim().is_empty() {
            return Err(Refusal::Refused("the script is empty".into()));
        }
        let data = self.data_root();
        let dir = package_doc::local_dir(&data, target)?;
        let place = self.rules_save_place();
        let own = self.rules.path.is_some() && !place.copy;
        let file = if own { place.file } else { free_name(&dir, &place.file) };
        package_doc::put_item_file(&data, target, Kind::Rules, &file, Maps::default(), &self.rules.text)?;
        let path = dir.join(file);
        self.rules.mark_saved(&path);
        Ok(path)
    }

    pub(super) fn save_rules(&mut self) {
        let saved = self.save_package(None).and_then(|target| {
            let path = self.save_rules_item(&target).map_err(|e| e.to_string())?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            Ok(format!("Saved {name} in {}, which this browser keeps. Export gives you the file", package_label(&target)))
        });
        match saved {
            Ok(words) => self.info(words),
            Err(why) => self.error(why),
        }
    }

    /// The lens in front has a step to undo and one to redo. What is typed
    /// is the text's own.
    pub(super) fn rules_can(&self) -> (bool, bool) {
        match self.game_setup.game_type.lens {
            Lens::Presets => self.game_setup.presets.can(&self.rules.text),
            _ => self.rules.form.can(&self.rules.text),
        }
    }

    /// One step of what the Presets lens or the script's Options pane changed.
    pub(super) fn step_rules(&mut self, undo: bool) {
        let stepped = match self.game_setup.game_type.lens {
            Lens::Presets => self.presets_step(undo),
            _ => self.rules.form_step(undo),
        };
        if !stepped {
            self.edit_nothing(undo);
        }
    }

    /// The file changed on disk: nothing here follows one.
    pub(crate) fn rules_took_from_disk(&mut self) {}
}

/// `file`, or the first `<stem>-<n>.rules` there is no file of in `dir`.
fn free_name(dir: &Path, file: &str) -> String {
    let stem = file.strip_suffix(".rules").unwrap_or(file);
    let mut names = std::iter::once(file.to_owned()).chain((2..).map(|n| format!("{stem}-{n}.{EXTENSION}")));
    names.find(|name| !dir.join(name).fs_exists()).expect("there is always another number")
}
