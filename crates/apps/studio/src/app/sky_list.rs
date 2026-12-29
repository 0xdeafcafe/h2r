//! What is in the level's sky as one list, nearest first, and what is done to
//! it by hand (docs/apps/studio/design/skybox.md, "The list"): which are
//! picked, their order, copies and names, and a drag that turns the sky. The
//! Sky pane, the picture and the Skybox screen all work on this one.
//!
//! Every layer of the sky's document is a row. A sky has one set of clouds: a
//! level whose document has none may have a `clds` tag (`app::clouds`), and
//! that is a row too ([`Item::Volume`]). The renderer draws it over all of the
//! painted sky, so it is the first row and stays there.

use sky_edit::turn::between;
use sky_edit::{Clip, Kind, Layer, Op, Sky, Worth, angles};
use timeline::host_clock::Instant;

use super::App;
use super::clouds_hands::CloudGrip;
use super::environment::level_sky::NONE;
use super::environment::{self as env, SkyPick};
use super::level_tab::LevelTab;
use super::shortcuts::Command;
use super::sky_place::{Bring, TakeTo};
use super::sky_scene::Deed;
use super::world_tool::WorldTool;
use super::clouds;
use super::sky_pick;

/// One row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// A layer of the sky's document, by its id.
    Layer(String),
    /// The clouds of the level's `clds` tag, where its sky has none of its
    /// own.
    Volume,
}

impl Item {
    pub fn layer(&self) -> Option<&str> {
        if let Item::Layer(id) = self { Some(id) } else { None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub item: Item,
    /// What it is; `None` for the clouds of a tag.
    pub kind: Option<Kind>,
    pub hidden: bool,
    /// Why a build leaves it out: it is not on this disc, or does not read.
    pub trouble: Option<String>,
    /// The level it is of is being read, and it is not in the pictures yet.
    pub reading: bool,
}

/// How a row is pressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Press {
    #[default]
    One,
    /// With Shift: all from the one pressed before to this.
    Run,
    /// With Command: this one more, or no longer.
    More,
}

/// The rows that are picked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picked {
    all: Vec<Item>,
    /// The one whose numbers show: the last that was pressed.
    lead: Option<Item>,
    /// Where a run begins.
    from: Option<Item>,
}

impl Picked {
    pub fn all(&self) -> &[Item] {
        &self.all
    }

    pub fn lead(&self) -> Option<&Item> {
        self.lead.as_ref()
    }

    pub fn has(&self, item: &Item) -> bool {
        self.all.contains(item)
    }

    /// The layers among them.
    pub fn layers(&self) -> Vec<String> {
        self.all.iter().filter_map(Item::layer).map(str::to_owned).collect()
    }

    fn set(&mut self, all: Vec<Item>) {
        self.lead = all.first().cloned();
        self.from.clone_from(&self.lead);
        self.all = all;
    }

    /// `item` of the list `rows` is pressed.
    pub fn press(&mut self, item: &Item, press: Press, rows: &[Item]) {
        let place = |of: &Item| rows.iter().position(|r| r == of);
        let Some(to) = place(item) else { return };
        match press {
            Press::One => return self.set(vec![item.clone()]),
            Press::Run => {
                let from = self.from.as_ref().and_then(place).unwrap_or(to);
                self.from = Some(rows[from].clone());
                self.all = rows[from.min(to)..=from.max(to)].to_vec();
            }
            Press::More => {
                self.from = Some(item.clone());
                if self.has(item) {
                    self.all.retain(|i| i != item);
                    self.lead = self.all.last().cloned();
                    return;
                }
                self.all.push(item.clone());
            }
        }
        self.lead = Some(item.clone());
    }

    /// Lets go of what is not in `rows` any more.
    fn keep(&mut self, rows: &[Item]) {
        self.all.retain(|i| rows.contains(i));
        self.from = self.from.take().filter(|i| rows.contains(i));
        self.lead = self.lead.take().filter(|i| rows.contains(i)).or_else(|| self.all.last().cloned());
    }
}

/// What is done to the rows that are picked.
#[derive(Clone, Debug, PartialEq)]
pub enum Arrange {
    Nearer,
    Further,
    /// Together under so many rows from the top.
    To(usize),
    Hide(bool),
    /// These alone; when they are alone, all again.
    Only,
    /// Every row, picked or not.
    ShowAll,
    Duplicate,
    Remove,
    Rename(String),
    /// Half way round the eye.
    OtherSide,
}

/// A command of the sky that a menu or a key gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SkyAction {
    /// The Skybox screen.
    Open,
    /// The Sky pane, with one of its tabs in front.
    Show(SkyTab),
    /// The weather these words ask for (`app::weather`).
    Weather(String),
    /// One of the game's skies over the open level, each part of it a piece
    /// ([`App::sky_take`]).
    Take {
        map: Option<String>,
        path: Option<String>,
    },
    // The level's keys, which are the sky's while its tool is in hand
    // ([`App::sky_key`]).
    Copy,
    Cut,
    /// The layers this text has in it.
    Paste(String),
    Duplicate,
    Remove,
}

/// What a drag over the sky turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Turns {
    #[default]
    Sun,
    /// All but the sun.
    Sky,
    Picked,
}

impl Turns {
    pub const ALL: [Turns; 3] = [Turns::Sun, Turns::Sky, Turns::Picked];

    pub fn name(self) -> &'static str {
        match self {
            Turns::Sun => "The sun",
            Turns::Sky => "The whole sky",
            Turns::Picked => "What is picked",
        }
    }
}

/// A drag that is going on, with what it began from.
#[derive(Clone, Debug)]
struct Turning {
    what: Turns,
    from: [f32; 3],
    /// The sun's azimuth and height.
    sun: [f32; 2],
    sky: Option<Box<Sky>>,
    hour: f32,
    /// Its own number: one drag is one step of Undo, and the next another.
    number: u64,
}

/// The tabs of the Sky and weather pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkyTab {
    #[default]
    Mood,
    Weather,
    Clouds,
    Sky,
    Air,
}

impl SkyTab {
    pub const ALL: [SkyTab; 5] = [SkyTab::Mood, SkyTab::Weather, SkyTab::Clouds, SkyTab::Sky, SkyTab::Air];

    pub fn name(self) -> &'static str {
        match self {
            SkyTab::Mood => "Mood",
            SkyTab::Weather => "Weather",
            SkyTab::Clouds => "Clouds",
            SkyTab::Sky => "Sky",
            SkyTab::Air => "Air",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            SkyTab::Mood => "One pick for the whole look of the level: its light, sky, fog, weather, wind and water",
            SkyTab::Weather => "Pick the weather and the hour, and all of the sky and the air is set to match",
            SkyTab::Clouds => "The clouds: what kind, how many, how large, how high and how they blow",
            SkyTab::Sky => "The sky itself: its sun, its moon, its layers, its light and what is behind them",
            SkyTab::Air => "The fog, the wind, and what is in the air",
        }
    }
}

/// The list's state.
#[derive(Debug, Default)]
pub struct State {
    picked: Picked,
    pub turns: Turns,
    turning: Option<Turning>,
    pub(super) drags: u64,
    /// The layer that is being sized, as it was when that drag began.
    pub(super) sizing: Option<(u64, Box<sky_edit::Layer>)>,
    /// The tab of the pane that shows.
    pub tab: SkyTab,
    /// Asked for from elsewhere: the pane brings the list into view.
    pub show: bool,
    /// Where the sky is looked at from.
    pub(super) from: super::sky_from::Kept,
}

impl State {
    /// The number of a drag that begins now: all of it is one step of Undo.
    pub(super) fn next_drag(&mut self) -> u64 {
        self.drags += 1;
        self.drags
    }
}

pub(super) const NO_PICK: &str = "Pick something in the sky first";
pub(crate) const VOLUME_FIRST: &str = "The level's clouds are drawn over all of the sky, so they stay first";
pub(crate) const VOLUME_ALONE: &str = "The level's clouds are not of the painted sky: do this to them alone";
/// Where the clouds are seen from when a drag says only which way it is: to
/// clouds so high it is the same from all of a level.
const EYE: [f32; 3] = [0.0; 3];
/// Where the arrows take hold of the clouds, in degrees over the horizon.
const CLOUDS_UP: f32 = 30.0;
/// How near the sun a click picks it, in degrees.
const SUN_REACH: f32 = 2.5;

#[cfg_attr(test, heard_macro::heard(looks(sky_items, sky_rows, sky_turns_off, sky_under)))]
impl App {
    /// Whether the level's clouds are those of its `clds` tag.
    pub(crate) fn sky_has_volume(&mut self) -> bool {
        !clouds::in_its_sky(self) && clouds::find(self).is_ok_and(|tag| tag.found())
    }

    /// The nearest clouds that show in the level's own sky, and how much of it
    /// they cover now.
    pub(in crate::app) fn sky_cover(&self) -> Option<(&str, f32)> {
        let hour = self.sky_hour();
        self.level_sky()?.layers.iter().rev().filter(|l| !l.hidden).find_map(|l| match &l.kind {
            Kind::Clouds(clouds) => Some((l.id.as_str(), sky_edit::day::at(&clouds.cover, hour))),
            _ => None,
        })
    }

    /// Has them cover so much. A drag that began is one step of Undo.
    pub(in crate::app) fn sky_set_cover(&mut self, cover: f32, begin: bool) -> Result<(), String> {
        let (id, _) = self.sky_cover().ok_or("The level's sky has no clouds that show")?;
        let (dial, hour) = (format!("{id}.cover"), self.sky_hour());
        let to = Worth::Number { value: cover, range: [0.0, 1.0], unit: "" };
        let op = self.own_sky()?.turn_dial(&dial, hour, to).map_err(|e| e.to_string())?;
        let drag = if begin { self.sky_list.next_drag() } else { self.sky_list.drags };
        self.level_sky_drag(&[op], drag)
    }

    /// The list, nearest first.
    pub fn sky_items(&mut self) -> Vec<Item> {
        let volume = self.sky_has_volume();
        let layers = self.level_sky().map_or(&[][..], |sky| &sky.layers);
        let layers = layers.iter().rev().map(|l| Item::Layer(l.id.clone()));
        volume.then_some(Item::Volume).into_iter().chain(layers).collect()
    }

    /// The same with what each is. What is picked and gone is let go of.
    pub fn sky_rows(&mut self) -> Vec<Row> {
        let items = self.sky_items();
        self.sky_list.picked.keep(&items);
        let volume = clouds::hidden(self);
        let row = |item: Item| {
            let layer = item.layer().and_then(|id| self.level_sky()?.layer(id));
            let trouble = layer.and_then(|l| {
                self.level_sky_notes().iter().find_map(|note| super::sky_scene::why_out(note, &l.id)).map(str::to_owned)
            });
            let reading = layer.is_some_and(|l| self.level_sky_reading().contains(&l.id));
            Row { kind: layer.map(|l| l.kind.clone()), hidden: if item == Item::Volume { volume } else { layer.is_some_and(|l| l.hidden) }, trouble, reading, item }
        };
        items.into_iter().map(row).collect()
    }

    pub fn sky_picked(&self) -> &Picked {
        &self.sky_list.picked
    }

    /// Presses `item` in the list.
    pub fn sky_press(&mut self, item: &Item, press: Press) {
        let items = self.sky_items();
        self.sky_list.picked.press(item, press, &items);
        // A layer press lets go of the sun.
        let on = if *item == Item::Volume { SkyPick::Clouds } else { SkyPick::Sky };
        self.pairing.environment.picked = Some(on);
    }

    /// Picks `items` and nothing else, the first of them the one whose
    /// numbers show.
    pub fn sky_pick(&mut self, items: Vec<Item>) {
        if !items.is_empty() && self.pairing.environment.picked == Some(SkyPick::Sun) {
            self.pairing.environment.picked = Some(SkyPick::Sky);
        }
        self.sky_list.picked.set(items);
    }

    pub fn sky_sun_picked(&self) -> bool {
        self.sky_picked().lead().is_none() && self.pairing.environment.picked == Some(SkyPick::Sun)
    }

    /// The sun belongs to the day, so it has no layer to move in the list.
    pub fn sky_pick_sun(&mut self) {
        self.sky_pick(Vec::new());
        self.pairing.environment.picked = Some(SkyPick::Sun);
    }

    /// Picks the level's clouds in the Sky tool, which has their numbers.
    pub fn sky_pick_volume(&mut self) -> Result<(), String> {
        self.take_world_tool(WorldTool::Sky)?;
        if clouds::in_its_sky(self) {
            let id = self.sky_cover().map(|(id, _)| id.to_owned());
            self.sky_pick(id.into_iter().map(Item::Layer).collect());
            self.sky_list.show = true;
            return Ok(());
        }
        self.sky_pick(vec![Item::Volume]);
        // A drag in the picture moves what is being worked on.
        self.sky_list.turns = Turns::Picked;
        self.sky_list.show = true;
        Ok(())
    }

    /// Opens the sky of the level that is open on the Skybox screen, with
    /// `id` picked when it is named.
    pub fn open_skybox(&mut self, id: Option<&str>) -> Result<(), String> {
        if !self.session.is_open() {
            return Err("Open a level first: its sky is what this changes".to_owned());
        }
        if let Some(id) = id
            && self.own_sky()?.layer(id).is_none()
        {
            return Err(format!("the sky has no layer called {id:?}"));
        }
        self.open_world()?;
        // The level's keys are the sky's too when the World is in front.
        self.take_world_tool(WorldTool::Sky)?;
        if self.level_tools() {
            self.choose_level_tab(LevelTab::Sky);
        }
        if let Some(id) = id {
            self.sky_pick(vec![Item::Layer(id.to_owned())]);
        }
        self.sky_list.show = true;
        Ok(())
    }

    /// Gives the open level the sky `path` of `map` with each part of it a
    /// piece, in place of the one it has: the level's own with neither. One
    /// step of Undo. Answers what of it did not come across.
    pub fn sky_take(&mut self, map: Option<&str>, path: Option<&str>) -> Result<Vec<String>, String> {
        if !self.session.is_open() {
            return Err("Open the level first that this sky is for".to_owned());
        }
        let notes = self.sky_take_part(map, path, &Bring::ALL, TakeTo::InPlace)?;
        self.open_skybox(None)?;
        Ok(notes)
    }

    /// The layers that are picked, for something that is done to layers.
    fn sky_layers(&self, volume: &str) -> Result<Vec<String>, String> {
        let layers = self.sky_list.picked.layers();
        match (layers.is_empty(), self.sky_list.picked.has(&Item::Volume)) {
            (_, true) => Err(volume.to_owned()),
            (true, false) => Err(NO_PICK.to_owned()),
            (false, false) => Ok(layers),
        }
    }

    pub(super) fn own_sky(&self) -> Result<Sky, String> {
        self.level_sky().cloned().ok_or_else(|| NONE.to_owned())
    }

    /// Does `what` to what is picked, one step of Undo.
    pub fn sky_arrange(&mut self, what: &Arrange) -> Result<(), String> {
        let said = |e: sky_edit::Error| e.to_string();
        if *what == Arrange::Remove && self.sky_list.picked.all == [Item::Volume] {
            let done = clouds::remove(self)?;
            self.info(done);
            return Ok(());
        }
        // The clouds of the tag are hidden for as long as ick is open: they
        // are the level's and not the painted sky's.
        let volume = self.sky_list.picked.has(&Item::Volume);
        match what {
            Arrange::Hide(hidden) if volume => {
                clouds::set_hidden(self, *hidden);
                if self.sky_list.picked.layers().is_empty() {
                    return Ok(());
                }
            }
            Arrange::ShowAll if clouds::hidden(self) => {
                clouds::set_hidden(self, false);
                if self.level_sky().is_none() {
                    return Ok(());
                }
            }
            _ => {}
        }
        let sky = self.own_sky()?;
        if *what == Arrange::ShowAll {
            return self.level_sky_edit_all(&sky.all_shown());
        }
        let moves = matches!(what, Arrange::Nearer | Arrange::Further | Arrange::To(_));
        let ids = match what {
            Arrange::Hide(_) if volume => self.sky_list.picked.layers(),
            _ => self.sky_layers(if moves { VOLUME_FIRST } else { VOLUME_ALONE })?,
        };
        let mut picks = None;
        let ops = match what {
            Arrange::Nearer => sky.stepped(&ids, true),
            Arrange::Further => sky.stepped(&ids, false),
            Arrange::To(row) => {
                // The rows count from the top, where the clouds may be.
                let over = usize::from(self.sky_has_volume());
                sky.carried(&ids, sky.layers.len().saturating_sub(row.saturating_sub(over)))
            }
            Arrange::Hide(hidden) => sky.hidden(&ids, *hidden),
            Arrange::Only => sky.alone(&ids),
            Arrange::ShowAll => Ok(sky.all_shown()),
            Arrange::Remove => {
                picks = Some(Vec::new());
                sky.without(&ids)
            }
            Arrange::Duplicate => sky.doubled(&ids).map(|(ops, made)| {
                picks = Some(made);
                ops
            }),
            Arrange::Rename(name) => {
                let [id] = &ids[..] else { return Err("Pick one alone to name it".to_owned()) };
                sky.renamed(id, name).map(|(ops, name)| {
                    picks = Some(vec![name]);
                    ops
                })
            }
            Arrange::OtherSide => {
                let hour = self.sky_hour();
                ids.iter().map(|id| sky.turned_layer(id, [180.0, 0.0], hour)).collect()
            }
        };
        self.level_sky_edit_all(&ops.map_err(said)?)?;
        if let Some(picks) = picks {
            self.sky_pick_layers(picks);
        }
        Ok(())
    }

    /// Picks layers given furthest first.
    fn sky_pick_layers(&mut self, ids: Vec<String>) {
        self.sky_pick(ids.into_iter().rev().map(Item::Layer).collect());
    }

    /// The layers that are picked as text, for the clipboard.
    pub fn sky_copy(&self) -> Result<String, String> {
        let ids = self.sky_layers(VOLUME_ALONE)?;
        Ok(self.own_sky()?.copied(&ids).map_err(|e| e.to_string())?.text())
    }

    /// Puts the layers `text` has in over what is picked, one step of Undo,
    /// and picks them. A picture or a mesh of another level's package is
    /// named, and is not there until it is put in this one.
    pub fn sky_paste(&mut self, text: &str) -> Result<(), String> {
        let clip = Clip::read(text).ok_or("Nothing of a sky is copied")?;
        let sky = self.own_sky()?;
        let picked = self.sky_list.picked.layers();
        let over = sky.layers.iter().rposition(|l| picked.contains(&l.id)).map_or(sky.layers.len(), |at| at + 1);
        let (ops, made) = sky.pasted(&clip.sky_layers, over).map_err(|e| e.to_string())?;
        self.level_sky_edit_all(&ops)?;
        self.sky_pick_layers(made);
        Ok(())
    }

    /// What the key for `command` does to the sky, while the Sky tool is in
    /// hand and there is something for it. `system` is the clipboard's text.
    pub fn sky_key(&self, command: Command, system: impl FnOnce() -> Option<String>) -> Option<SkyAction> {
        if self.world_tool() != WorldTool::Sky && self.level_tab() != Some(LevelTab::Sky) {
            return None;
        }
        if command == Command::Paste {
            return system().filter(|text| Clip::read(text).is_some()).map(SkyAction::Paste);
        }
        let action = match command {
            Command::Copy => SkyAction::Copy,
            Command::Cut => SkyAction::Cut,
            Command::Duplicate => SkyAction::Duplicate,
            Command::Delete => SkyAction::Remove,
            _ => return None,
        };
        (!self.sky_list.picked.all.is_empty()).then_some(action)
    }

    pub fn sky_act(&mut self, action: &SkyAction) -> Result<(), String> {
        match action {
            SkyAction::Open => self.open_skybox(None),
            SkyAction::Show(tab) => {
                self.take_world_tool(WorldTool::Sky)?;
                self.sky_list.tab = *tab;
                Ok(())
            }
            SkyAction::Weather(words) => {
                let done = self.weather_words(words)?;
                self.info(std::iter::once(done.is).chain(done.notes).collect::<Vec<_>>().join(". "));
                Ok(())
            }
            SkyAction::Take { map, path } => self.sky_do(Deed::Take { map: map.clone(), path: path.clone() }),
            SkyAction::Copy | SkyAction::Cut => {
                let text = self.sky_copy()?;
                self.interact.hand_over(text);
                if *action == SkyAction::Cut { self.sky_arrange(&Arrange::Remove) } else { Ok(()) }
            }
            SkyAction::Paste(text) => self.sky_paste(text),
            SkyAction::Duplicate => self.sky_arrange(&Arrange::Duplicate),
            SkyAction::Remove => self.sky_arrange(&Arrange::Remove),
        }
    }

    /// The hour the sky stands at.
    pub(crate) fn sky_hour(&self) -> f32 {
        self.pairing.environment.hour_now(Instant::now()).rem_euclid(24.0)
    }

    /// Why a drag cannot turn `what` now.
    pub fn sky_turns_off(&mut self, what: Turns) -> Option<&'static str> {
        const SCRIPTED: &str = "The level's script moves its sun";
        const LEVELS: &str = "It is the level's own sky, which turns no way. Pick a sky to start from first";
        if what == Turns::Picked && self.sky_turns_clouds() {
            return self.clouds_stay();
        }
        let picked = &self.sky_list.picked;
        match what {
            Turns::Sun => {
                let scripted = self.pairing.environment.draft.kind == env::CycleKind::Scripted;
                (self.level_sky().is_none() && scripted).then_some(SCRIPTED)
            }
            _ if self.level_sky().is_none() => Some(LEVELS),
            Turns::Sky => None,
            Turns::Picked if picked.all.is_empty() => Some(NO_PICK),
            Turns::Picked => picked.layers().is_empty().then_some(NO_PICK),
        }
    }

    /// Whether what is picked is the clouds with depth and nothing else: a drag
    /// moves them over the level, and turns nothing.
    fn sky_turns_clouds(&self) -> bool {
        self.sky_list.picked.all == [Item::Volume]
    }

    /// A drag begins on the sky, on what is seen towards `from`.
    pub fn sky_turn_begin(&mut self, from: [f32; 3]) -> Result<(), String> {
        let what = self.sky_list.turns;
        if let Some(why) = self.sky_turns_off(what) {
            return Err(why.to_owned());
        }
        if what == Turns::Picked && self.sky_turns_clouds() {
            return self.clouds_hold(CloudGrip::Body, EYE, from, from);
        }
        let sun = match what {
            Turns::Sun => {
                let lights = sky_pick::lights(self, Instant::now()).ok_or("The level's sky has no sun")?;
                angles(lights.sun)
            }
            _ => [0.0; 2],
        };
        let (hour, number) = (self.sky_hour(), self.sky_list.next_drag());
        let sky = self.level_sky().cloned().map(Box::new);
        let turning = Turning { what, from, sun, sky, hour, number };
        // What cannot be turned says so before it is dragged.
        if let (Turns::Picked, Some(sky)) = (what, &turning.sky) {
            self.turned_by(sky, [0.0; 2], hour)?;
        }
        self.sky_list.turning = Some(turning);
        Ok(())
    }

    /// The changes that take what is picked so far from where `sky` has it.
    fn turned_by(&self, sky: &Sky, by: [f32; 2], hour: f32) -> Result<Vec<Op>, String> {
        let ids = self.sky_list.picked.layers();
        ids.iter().map(|id| sky.turned_layer(id, by, hour).map_err(|e| e.to_string())).collect()
    }

    /// The drag is at `to` now. `level`: it goes round and no higher.
    pub fn sky_turn_to(&mut self, to: [f32; 3], level: bool) -> Result<(), String> {
        if self.clouds_held().is_some() {
            return self.clouds_pull(to, level);
        }
        let Some(turning) = self.sky_list.turning.clone() else { return Ok(()) };
        let [round, up] = between(turning.from, to);
        let by = [round, if level { 0.0 } else { up }];
        let ops = match (turning.what, &turning.sky) {
            (Turns::Sun, _) => {
                let [yaw, pitch] = turning.sun;
                return env::set_sun(self, yaw + by[0], (pitch + by[1]).clamp(-90.0, 90.0)).map(drop);
            }
            (_, None) => return Ok(()),
            (Turns::Sky, Some(sky)) => vec![sky.turned_round(by[0])],
            (Turns::Picked, Some(sky)) => self.turned_by(sky, by, turning.hour)?,
        };
        self.level_sky_drag(&ops, turning.number)
    }

    /// The drag is over. `put_back`: all of it is as it was before.
    pub fn sky_turn_end(&mut self, put_back: bool) -> Result<(), String> {
        if self.clouds_held().is_some() {
            self.clouds_let_go(put_back);
            return Ok(());
        }
        let done = match self.sky_list.turning.as_ref().map(|t| t.from) {
            Some(from) if put_back => self.sky_turn_to(from, false),
            _ => Ok(()),
        };
        self.sky_list.turning = None;
        done
    }

    pub fn sky_turning(&self) -> bool {
        self.sky_list.turning.is_some() || self.clouds_held().is_some()
    }

    /// Turns `what` by degrees round and up at once, one step of Undo.
    pub fn sky_turn_by(&mut self, what: Turns, by: [f32; 2]) -> Result<(), String> {
        let was = std::mem::replace(&mut self.sky_list.turns, what);
        // The clouds are taken hold of where they are, over the horizon.
        let up = if what == Turns::Picked && self.sky_turns_clouds() { CLOUDS_UP } else { 0.0 };
        let done = self.sky_turn_begin(sky_edit::way(0.0, up)).and_then(|()| {
            let done = self.sky_turn_to(sky_edit::way(by[0], up + by[1]), false);
            self.sky_list.turning = None;
            self.clouds_let_go(false);
            done
        });
        self.sky_list.turns = was;
        done
    }

    /// What a click on the sky towards `way` could pick, the nearest first;
    /// `None` among them is the sun.
    pub fn sky_under(&mut self, way: [f32; 3]) -> Vec<Option<Item>> {
        let mut out = Vec::new();
        let hour = self.sky_hour();
        if let Some(sky) = self.level_sky().cloned() {
            // A piece is drawn over all paint, and over the pieces behind it
            // in the list, however far off either is.
            if sky.pieces().next().is_some()
                && let Ok(shown) = if self.reads_kept_aside() { self.sky_seen() } else { self.sky_shown(Some(hour)).map(std::sync::Arc::new) }
            {
                let hits: Vec<&String> =
                    shown.scene.hits(&shown.paints, way).iter().map(|(i, _)| &shown.scene.pieces[*i].id).collect();
                out.extend(
                    sky.layers.iter().rev().filter(|l| hits.contains(&&l.id)).map(|l| Some(Item::Layer(l.id.clone()))),
                );
            }
            let loaded = std::sync::Arc::clone(self.pairing.environment.own.loaded());
            if let Ok(now) = sky.drawn(hour, 0.0, loaded.pictures()) {
                out.extend(now.under(way).into_iter().map(|id| Some(Item::Layer(id.to_owned()))));
            }
        }
        let sun = sky_pick::lights(self, Instant::now()).map(|l| l.sun);
        if sun.is_some_and(|sun| sky_edit::apart(sun, way) <= SUN_REACH) {
            out.push(None);
        }
        // Where there is cloud in it is not known here, so it is behind what
        // is.
        if sky_pick::open_sky_pick(way, sky_pick::has_clouds(self)) == SkyPick::Clouds {
            out.push(Some(Item::Volume));
        }
        out
    }

    /// A click on the open sky towards `way`: picks the nearest there, and
    /// with it picked already the one behind it.
    pub fn sky_click(&mut self, way: [f32; 3], press: Press) {
        let under = self.sky_under(way);
        let sun = self.pairing.environment.picked == Some(SkyPick::Sun);
        let lead = self.sky_list.picked.lead().cloned();
        let on = under.iter().position(|at| match at {
            Some(item) => Some(item) == lead.as_ref(),
            None => sun && lead.is_none(),
        });
        let next = match on {
            Some(on) if press == Press::One => under.get((on + 1) % under.len()),
            _ => under.first(),
        };
        match next {
            Some(Some(item)) => {
                self.sky_press(&item.clone(), press);
                self.sky_list.show = true;
            }
            at => {
                let on = if at.is_some() { SkyPick::Sun } else { SkyPick::Sky };
                self.pairing.environment.picked = Some(on);
                if press == Press::One {
                    self.sky_pick(Vec::new());
                }
            }
        }
    }
}

/// `layer` as its row and its fields call it.
pub fn kind_name(kind: &Kind) -> &'static str {
    match kind {
        Kind::Stars(_) => "stars",
        Kind::Moon(_) => "a moon",
        Kind::Planet(_) => "a planet",
        Kind::Ring(_) => "the ring",
        Kind::Clouds(_) => "clouds",
        Kind::Far(_) => "hills far off",
        Kind::Piece(_) => "a piece",
    }
}

impl Row {
    /// Its layer's own name in words.
    pub fn name(&self) -> String {
        match &self.item {
            Item::Layer(id) => super::pools::words(id),
            Item::Volume => "Clouds".to_owned(),
        }
    }
}

#[cfg(test)]
#[path = "sky_list_tests.rs"]
mod tests;
