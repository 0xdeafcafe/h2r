//! Choose the sandbox sources for each mode, and the one physics both share, and
//! try the result on the open level.

use dear_imgui_rs::Ui;
use vfs::level_map::{Mix, NATIVE, SandboxOffer};

use crate::App;
use crate::play::setup::{self, Sandbox, current, try_mix};
use crate::sandbox_library::{self, Kept};
use crate::ui::kit::button::{self, Button, Tone, Tool};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::{Shown, TextField};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{Row, Rows};
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{bar, tabs, touch};
use crate::ui::shell::Cx;

const PRESETS: [(&str, &str, Icon); 4] = [
    (NATIVE, "Map native", Icon::Level),
    ("halo1", "Halo", Icon::Disc),
    ("halo2", "Halo 2", Icon::Disc),
    ("halo3", "Halo 3", Icon::Disc),
];
const SAVED_MIX: &str = "sandbox-saved-mix";
const RETURN: Bound = Bound::Focused("Return");

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Multiplayer,
    Campaign,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Axis {
    Gameplay,
    /// One value for the match, the same in both modes.
    Physics,
    Weapons,
    Vehicles,
    Players,
    Characters,
    #[default]
    Hud,
}

impl Axis {
    const ALL: [Self; 7] = [
        Self::Gameplay,
        Self::Physics,
        Self::Weapons,
        Self::Vehicles,
        Self::Players,
        Self::Characters,
        Self::Hud,
    ];

    fn words(self) -> &'static str {
        match self {
            Self::Gameplay => "Gameplay",
            Self::Physics => "Physics",
            Self::Weapons => "Weapons",
            Self::Vehicles => "Vehicles",
            Self::Players => "Players",
            Self::Characters => "AI characters",
            Self::Hud => "HUD",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::Gameplay => "gameplay",
            Self::Physics => "physics",
            Self::Weapons => "weapons",
            Self::Vehicles => "vehicles",
            Self::Players => "bipeds",
            Self::Characters => "characters",
            Self::Hud => "hud",
        }
    }

    fn icon(self) -> Icon {
        match self {
            Self::Gameplay => Icon::Controller,
            Self::Physics => Icon::Collide,
            Self::Weapons => Icon::Weapon,
            Self::Vehicles => Icon::Vehicle,
            Self::Players => Icon::Players,
            Self::Characters => Icon::Bot,
            Self::Hud => Icon::Target,
        }
    }

    fn does(self) -> &'static str {
        match self {
            Self::Gameplay => "Chooses damage, melee and health rules",
            Self::Physics => setup::PHYSICS_DOES,
            Self::Weapons => "Chooses weapon and equipment roles, grenades and first-person arms",
            Self::Vehicles => "Chooses vehicle roles and placements",
            Self::Players => "Chooses player bodies, cameras and water sounds",
            Self::Characters => "Chooses the level’s AI cast",
            Self::Hud => "Chooses the HUD and its sound cues",
        }
    }

    fn allows_follow(self, mode: Mode) -> bool {
        self == Self::Characters || (mode == Mode::Campaign && self != Self::Physics)
    }
}

/// Keep explicit choices in the editor even when the effective ID compresses them.
#[derive(Clone, PartialEq, Eq)]
struct Choices {
    mix: Mix,
    campaign_cast_explicit: bool,
    campaign_gameplay_default: String,
}

impl Choices {
    fn parse(id: &str) -> Result<Self, String> {
        Sandbox::parse(id)?;
        let mut mix = Mix::parse(id)?;
        let axes = id.strip_prefix("mix:").unwrap_or_default();
        let axis = |key| {
            axes.split(',')
                .filter_map(|part| part.split_once('='))
                .find_map(|(name, value)| (name == key).then_some(value))
        };
        let campaign_cast_explicit = axis("characters").is_some();
        mix.multiplayer_characters = axis("multiplayer_characters").map(str::to_owned);
        let campaign_gameplay_default = if mix.campaign_overrides.gameplay.is_none() {
            mix.gameplay.clone()
        } else {
            mix.campaign.clone()
        };
        Ok(Self {
            mix,
            campaign_cast_explicit,
            campaign_gameplay_default,
        })
    }

    fn id(&self) -> String {
        let mut mix = self.mix.clone();
        if mix.campaign_overrides.gameplay.is_none()
            && self.campaign_gameplay_default != mix.gameplay
        {
            mix.campaign_overrides.gameplay = Some(self.campaign_gameplay_default.clone());
        }
        mix.id()
    }

    fn explicit(&self, mode: Mode, axis: Axis) -> Option<&str> {
        let m = &self.mix;
        let c = &m.campaign_overrides;
        match (mode, axis) {
            (_, Axis::Physics) => Some(&m.physics),
            (Mode::Multiplayer, Axis::Gameplay) => Some(&m.gameplay),
            (Mode::Multiplayer, Axis::Weapons) => Some(&m.weapons),
            (Mode::Multiplayer, Axis::Vehicles) => Some(&m.vehicles),
            (Mode::Multiplayer, Axis::Players) => Some(&m.bipeds),
            (Mode::Multiplayer, Axis::Characters) => m.multiplayer_characters.as_deref(),
            (Mode::Multiplayer, Axis::Hud) => Some(&m.hud),
            (Mode::Campaign, Axis::Gameplay) => c.gameplay.as_deref(),
            (Mode::Campaign, Axis::Weapons) => c.weapons.as_deref(),
            (Mode::Campaign, Axis::Vehicles) => c.vehicles.as_deref(),
            (Mode::Campaign, Axis::Players) => c.bipeds.as_deref(),
            (Mode::Campaign, Axis::Characters) => {
                self.campaign_cast_explicit.then_some(&m.characters)
            }
            (Mode::Campaign, Axis::Hud) => c.hud.as_deref(),
        }
    }

    fn source(&self, mode: Mode, axis: Axis) -> &str {
        self.explicit(mode, axis)
            .unwrap_or_else(|| match (mode, axis) {
                (Mode::Multiplayer, Axis::Characters) => &self.mix.bipeds,
                // Older IDs without a campaign gameplay choice inherit multiplayer gameplay.
                (Mode::Campaign, Axis::Gameplay) => &self.campaign_gameplay_default,
                _ => &self.mix.campaign,
            })
    }

    fn follow_words(&self, mode: Mode, axis: Axis) -> &'static str {
        match (mode, axis) {
            (Mode::Multiplayer, _) => "Follows Multiplayer Players",
            (Mode::Campaign, Axis::Gameplay)
                if self.campaign_gameplay_default != self.mix.campaign =>
            {
                "Keeps the opened mix’s campaign gameplay"
            }
            (Mode::Campaign, _) => "Follows the campaign preset",
        }
    }

    fn put(&mut self, mode: Mode, axis: Axis, source: Option<String>) {
        let m = &mut self.mix;
        let c = &mut m.campaign_overrides;
        match (mode, axis) {
            (_, Axis::Physics) => m.physics = source.expect("physics has a source"),
            (Mode::Multiplayer, Axis::Gameplay) => {
                m.gameplay = source.expect("gameplay has a source")
            }
            (Mode::Multiplayer, Axis::Weapons) => {
                m.weapons = source.expect("weapons have a source")
            }
            (Mode::Multiplayer, Axis::Vehicles) => {
                m.vehicles = source.expect("vehicles have a source")
            }
            (Mode::Multiplayer, Axis::Players) => m.bipeds = source.expect("players have a source"),
            (Mode::Multiplayer, Axis::Characters) => m.multiplayer_characters = source,
            (Mode::Multiplayer, Axis::Hud) => m.hud = source.expect("HUD has a source"),
            (Mode::Campaign, Axis::Gameplay) => c.gameplay = source,
            (Mode::Campaign, Axis::Weapons) => c.weapons = source,
            (Mode::Campaign, Axis::Vehicles) => c.vehicles = source,
            (Mode::Campaign, Axis::Players) => c.bipeds = source,
            (Mode::Campaign, Axis::Characters) => {
                self.campaign_cast_explicit = source.is_some();
                m.characters = source.unwrap_or_else(|| m.campaign.clone());
            }
            (Mode::Campaign, Axis::Hud) => c.hud = source,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Edit {
    choices: Choices,
    original: Choices,
    saved_name: Option<String>,
}

impl Edit {
    fn open(id: &str, saved_name: Option<String>) -> Result<Self, String> {
        let choices = Choices::parse(id)?;
        Ok(Self {
            original: choices.clone(),
            choices,
            saved_name,
        })
    }

    fn id(&self) -> String {
        self.choices.id()
    }

    fn saved_name(&self) -> Option<&str> {
        (self.choices == self.original)
            .then_some(self.saved_name.as_deref())
            .flatten()
    }

    fn is_changed(&self) -> bool {
        self.choices != self.original
    }

    fn change(&mut self, mode: Mode, edit: RowEdit) {
        let (axis, source, revert) = match edit {
            RowEdit::Source(axis, source) => (axis, source, false),
            RowEdit::Revert(axis) => (
                axis,
                self.original.explicit(mode, axis).map(str::to_owned),
                true,
            ),
        };
        if mode == Mode::Campaign && axis == Axis::Gameplay && source.is_none() {
            self.choices.campaign_gameplay_default = if revert {
                self.original.campaign_gameplay_default.clone()
            } else {
                self.choices.mix.campaign.clone()
            };
        }
        if self.choices.explicit(mode, axis) != source.as_deref() {
            self.choices.put(mode, axis, source);
        }
    }

    fn row_changed(&self, mode: Mode, axis: Axis) -> bool {
        self.choices.explicit(mode, axis) != self.original.explicit(mode, axis)
            || (mode == Mode::Campaign
                && axis == Axis::Gameplay
                && self.choices.source(mode, axis) != self.original.source(mode, axis))
    }
}

/// What a step did to the saved mixes: a new one has no `before`, a deleted
/// one no `after`.
#[derive(Clone)]
struct Change {
    package: String,
    before: Option<Kept>,
    after: Option<Kept>,
}

impl Change {
    fn apply(&self, app: &App, undo: bool) -> Result<(), String> {
        let (from, to) = if undo { (&self.after, &self.before) } else { (&self.before, &self.after) };
        sandbox_library::swap(app, &self.package, from.as_ref(), to.as_ref())
    }
}

/// One step of the history: the mix shown on its other side, and what it did
/// to the saved mixes.
struct Step {
    edit: Option<Edit>,
    change: Option<Change>,
}

struct Notice {
    words: &'static str,
    detail: String,
}

#[derive(Default)]
pub(crate) struct Mixer {
    level: Option<String>,
    setup_id: String,
    launched: Option<String>,
    edit: Option<Edit>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    mode: Mode,
    axis: Axis,
    /// What the Name field holds.
    name: String,
    offers: Vec<SandboxOffer>,
    notice: Option<Notice>,
    library_folded: [bool; 2],
    properties_folded: bool,
}

impl Mixer {
    fn sync(&mut self, level: Option<String>, setup_id: String) {
        if self.level == level && self.setup_id == setup_id {
            return;
        }
        // Play took the mix that is shown: it is still that mix.
        if self.level == level && self.edit.as_ref().is_some_and(|edit| edit.id() == setup_id) {
            self.setup_id = setup_id;
            return;
        }
        let edit = Edit::open(&setup_id, None).ok();
        *self = Self {
            level,
            setup_id,
            edit,
            ..Self::default()
        };
    }

    fn replace(&mut self, edit: Edit) {
        if self.edit.as_ref() == Some(&edit) {
            return;
        }
        self.push(edit, None);
    }

    fn push(&mut self, edit: Edit, change: Option<Change>) {
        let edit = self.edit.replace(edit);
        self.undo.push(Step { edit, change });
        self.redo.clear();
        self.shown_name();
    }

    /// The Name field follows the mix that is shown.
    fn shown_name(&mut self) {
        self.name = self.edit.as_ref().and_then(|edit| edit.saved_name.clone()).unwrap_or_default();
        self.notice = None;
    }

    /// The saved mix that has changes it was not saved with.
    pub(super) fn unsaved(&self) -> Option<&str> {
        let edit = self.edit.as_ref()?;
        edit.saved_name.as_deref().filter(|_| edit.is_changed())
    }

    /// The tab: the saved mix, or the page.
    pub(super) fn title(&self) -> &str {
        self.edit.as_ref().and_then(|edit| edit.saved_name.as_deref()).unwrap_or("Sandbox")
    }

    /// The change to the saved mixes that the next step takes back or does
    /// again.
    fn next_change(&self, undo: bool) -> Option<Change> {
        if undo { &self.undo } else { &self.redo }.last()?.change.clone()
    }

    pub(super) fn history(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    fn step(&mut self, undo: bool) {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        if let Some(step) = from.pop() {
            to.push(Step { edit: std::mem::replace(&mut self.edit, step.edit), change: step.change });
            self.shown_name();
        }
    }

    fn row_edit(&mut self, change: RowEdit) {
        if let Some(mut edit) = self.edit.clone() {
            edit.change(self.mode, change);
            self.replace(edit);
        }
    }

    fn refuse(&mut self, words: &'static str, detail: String) {
        self.notice = Some(Notice { words, detail });
    }
}

/// Undo or redo a step, in the package too when it changed the saved mixes.
pub(super) fn step(app: &mut App, undo: bool) {
    let change = app.sandbox_design.mixer.next_change(undo);
    match change.map_or(Ok(()), |change| change.apply(app, undo)) {
        Ok(()) => app.sandbox_design.mixer.step(undo),
        Err(why) => app.sandbox_design.mixer.refuse(if undo { "Could not undo this" } else { "Could not redo this" }, why),
    }
}

/// The name the mix `id` is saved under. A ready mix goes by its own.
fn saved_as(app: &App, id: &str) -> Option<String> {
    if PRESETS.iter().any(|preset| preset.0 == id) {
        return None;
    }
    let (name, _) = sandbox_library::list(app).ok()?.into_iter().find(|(_, saved)| saved == id)?;
    Some(name)
}

fn sync(app: &mut App) {
    let level = app.session.map_name().map(str::to_owned);
    let setup_id = current(app).sandbox.id().to_owned();
    let changed = app.sandbox_design.mixer.level != level;
    let was = app.sandbox_design.mixer.setup_id != setup_id || changed;
    app.sandbox_design.mixer.sync(level, setup_id);
    if was {
        let id = app.sandbox_design.mixer.edit.as_ref().filter(|edit| edit.saved_name.is_none()).map(Edit::id);
        if let Some(name) = id.and_then(|id| saved_as(app, &id)) {
            let mixer = &mut app.sandbox_design.mixer;
            if let Some(edit) = &mut mixer.edit {
                edit.saved_name = Some(name);
            }
            mixer.shown_name();
        }
    }
    app.sandbox_design.mixer.launched = app.pairing.published.as_ref()
        .filter(|p| p["state"] == "connected" && p["matches"] == "same")
        .and_then(|p| p["launched_sandbox"].as_str()).map(str::to_owned);
    if changed && !setup::multiplayer(app) {
        app.sandbox_design.mixer.mode = Mode::Campaign;
    }
}

/// The draft for the open level, or its Play setup before the first edit.
pub(crate) fn id(app: &App) -> String {
    let mixer = &app.sandbox_design.mixer;
    let setup = current(app);
    let setup_id = setup.sandbox.id();
    if app.session.map_name() == mixer.level.as_deref()
        && setup_id == mixer.setup_id
        && let Some(edit) = &mixer.edit
    {
        return edit.id();
    }
    setup_id.to_owned()
}

pub(crate) fn open_at(
    app: &mut App,
    id: &str,
    mode: Option<&str>,
    row: Option<&str>,
) -> Result<(), String> {
    let mode = match mode {
        Some("campaign") => Some(Mode::Campaign),
        Some("multiplayer") => Some(Mode::Multiplayer),
        None => None,
        _ => return Err("Choose multiplayer or campaign".into()),
    };
    let axis = row
        .map(|name| {
            Axis::ALL
                .into_iter()
                .find(|a| a.key() == name)
                .ok_or("Choose a sandbox row")
        })
        .transpose()?;
    super::open_mixer(app, id)?;
    let mixer = &mut app.sandbox_design.mixer;
    if let Some(mode) = mode {
        mixer.mode = mode;
    }
    if let Some(axis) = axis {
        mixer.axis = axis;
    }
    Ok(())
}

/// Select the mixer draft used for the picture and Try mix.
pub(crate) fn select(app: &mut App, id: &str) -> Result<(), String> {
    let name = saved_as(app, id);
    select_named(app, id, name)
}

fn select_named(app: &mut App, id: &str, name: Option<String>) -> Result<(), String> {
    if !app.session.is_open() {
        return Err("Open a level to choose a sandbox mix".into());
    }
    let edit = Edit::open(id, name)?;
    sync(app);
    app.sandbox_design.mixer.replace(edit);
    Ok(())
}

pub(crate) fn tools(cx: &mut Cx<'_, '_>) {
    sync(cx.app);
    let ui = cx.ui;
    let playing_off = (cx.app.pairing.game_start() == crate::play::pair::GameStart::Never)
        .then_some("Change Start the game in the Game menu first");
    let off = (!cx.app.session.is_open())
        .then_some("Open a level first")
        .or(playing_off);
    let trial = Button::new(
        "mix-try",
        "Try mix",
        "Starts a fresh play of the open level with this mix",
    )
    .icon(Icon::Play)
    .tone(Tone::Primary)
    .key(RETURN)
    .off(off);
    let mut go = false;
    let mixer = &mut cx.app.sandbox_design.mixer;
    bar::pane_bar(ui, "mix-tools", cx.room[0], trial.natural(ui), |end, _| match end {
        bar::End::Left => {
            if let Some(mode) = tabs::segmented_tips(
                ui,
                &["Multiplayer", "Campaign"],
                &[
                    "Edits the multiplayer choices",
                    "Edits the campaign choices",
                ],
                "mix-mode",
                (mixer.mode == Mode::Campaign) as usize,
            ) {
                mixer.mode = [Mode::Multiplayer, Mode::Campaign][mode];
            }
        }
        bar::End::Right => go |= trial.show(ui),
    });
    if go {
        trial_mix(cx.app);
    }
}

fn trial_mix(app: &mut App) {
    let requested = id(app);
    match try_mix(app, &requested) {
        Ok(()) => app.sandbox_design.mixer.notice = None,
        Err(why) => app.sandbox_design.mixer.refuse("Could not try this mix", why),
    }
}

fn use_for_play(app: &mut App, reload: bool) {
    let requested = id(app);
    let next = current(app).patch(&serde_json::json!({"sandbox":requested}));
    if let Err(why) = next.and_then(|setup| setup::set(app, setup)) {
        app.sandbox_design.mixer.refuse("Could not change Play setup", why);
    } else if reload {
        trial_mix(app);
    }
}

pub(crate) fn pane(id: &str, cx: &mut Cx<'_, '_>) {
    sync(cx.app);
    match id {
        "mixes" => mixes(cx),
        "mix-properties" => properties(cx),
        _ => {}
    }
}

fn mixes(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let mut use_setup = false;
    let mut close = false;
    let mut asked = None;
    let requested = id(cx.app);
    let mixer = &mut cx.app.sandbox_design.mixer;
    let pending = mixer.launched.as_deref().is_some_and(|active| active != requested);
    let already_set = (!pending && requested == mixer.setup_id).then_some("Play already uses these choices");
    let play_off = (!cx.app.session.is_open())
        .then_some("Open a level first")
        .or((cx.app.pairing.game_start() == crate::play::pair::GameStart::Never)
            .then_some("Change Start the game in the Game menu first"))
        .or(already_set);
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    dock.top(size::PANE_TOOLS, |bar| bar::pane_tools(ui, bar.width(), size::TOOL, |end| match end {
        bar::End::Left => {
            let no_level = mixer.level.is_none().then_some("Open a level first");
            let named = mixer.edit.as_ref().is_some_and(|edit| edit.saved_name.is_some());
            for (what, icon, name, tip, off) in [
                (Asked::New, Icon::New, "New mix", "Saves a new mix with every part from the map", no_level),
                (Asked::Duplicate, Icon::Duplicate, "Duplicate", "Saves a copy of these choices and shows it", no_level),
                (Asked::Delete, Icon::Delete, "Delete", "Deletes the picked mix from the package. Undo brings it back",
                    no_level.or((!named).then_some("Pick a saved mix first"))),
            ] {
                if !matches!(what, Asked::New) {
                    bar::next(ui);
                }
                if Tool::new(&format!("mix-{}", name.split(' ').next().unwrap_or(name).to_lowercase()), icon, name, tip).key(RETURN).off(off).show(ui) {
                    asked = Some(what);
                }
            }
        }
        bar::End::Right => {
            let menu = Tool::new("mix-options", Icon::More, "Mix options", "Commands for the current mix").show(ui);
            button::fly_out(ui, "mix-options-menu", menu, || {
                let apply = Button::new(
                    "mix-apply",
                    if pending { "Reload to use them" } else { "Use for Play" },
                    "Keeps these choices for the open level in this session",
                ).key(RETURN).off(play_off);
                use_setup = apply.show(ui);
                close = Tool::new("mix-close", Icon::Close, "Close mixer", "Closes the sandbox mixer")
                    .key(RETURN).show(ui);
            });
        }
    }));
    if close {
        super::exit(cx.app);
        return;
    }
    if use_setup {
        use_for_play(cx.app, pending);
    }
    match asked {
        Some(Asked::New) => new_mix(cx.app),
        Some(Asked::Duplicate) => duplicate(cx.app),
        Some(Asked::Delete) => delete_shown(cx.app),
        None => {}
    }
    let selected_id = id(cx.app);
    let selected_name = cx.app.sandbox_design.mixer.edit.as_ref().and_then(|edit| edit.saved_name.clone());
    let changed = cx.app.sandbox_design.mixer.unsaved().is_some();
    let off = (!cx.app.session.is_open()).then_some("Open a level first");
    let mut selected = None;
    dock.rest().scroll(ui, "mix-library", |column| column.put(|_| Rows::default().within(ui, || {
        let mixer = &mut cx.app.sandbox_design.mixer;
        let mut ready = !mixer.library_folded[0];
        let mut saved = !mixer.library_folded[1];
        form::band(ui, "mix-ready", "Ready-made", "", &mut ready);
        mixer.library_folded[0] = !ready;
        if ready {
            for (id, name, icon) in PRESETS {
                let at = Row::new(&format!("mix-preset-{id}"), name)
                    .list()
                    .pitch(size::PROPERTY)
                    .icon(icon)
                    .selected(selected_name.is_none() && selected_id == id, cx.focused)
                    .does("Uses this preset for the multiplayer and campaign choices")
                    .off(off)
                    .show(ui);
                if at.clicked {
                    selected = Some((id.to_owned(), None));
                }
            }
        }
        form::band(ui, "mix-saved", "Saved", "", &mut saved);
        cx.app.sandbox_design.mixer.library_folded[1] = !saved;
        if !saved {
            return;
        }
        match sandbox_library::list(cx.app) {
            Ok(rows) => {
                if rows.is_empty() {
                    feedback::message(
                        ui,
                        Level::Info,
                        "No saved mixes in this package",
                        ui.content_region_avail()[0],
                    );
                }
                for (name, id) in rows {
                    let picked = selected_name.as_deref() == Some(name.as_str());
                    let at = Row::new(&format!("mix-saved-{name}"), &name)
                        .list()
                        .pitch(size::PROPERTY)
                        .icon(Icon::Layers)
                        .selected(picked, cx.focused)
                        .changed(picked && changed)
                        .does("Selects this mix. Drag it onto the picture to preview it")
                        .off(off)
                        .show(ui);
                    if at.clicked {
                        selected = Some((id.clone(), Some(name.clone())));
                    }
                    if off.is_none() {
                        drag::carry(ui, &at.at, || Carried {
                            what: Cargo::Entry {
                                of: SAVED_MIX.to_owned(),
                                key: id,
                            },
                            name,
                            icon: Icon::Layers,
                            picture: None,
                            count: 1,
                        });
                    }
                }
            }
            Err(why) => notice(ui, "Could not read the saved mixes", &why),
        }
    })));
    if let Some((id, name)) = selected
        && let Err(why) = select_named(cx.app, &id, name)
    {
        cx.app
            .sandbox_design
            .mixer
            .refuse("Could not select this mix", why);
    }
}

/// A command of the Mixes pane.
#[derive(Clone, Copy)]
enum Asked {
    New,
    Duplicate,
    Delete,
}

fn notice(ui: &Ui, words: &str, detail: &str) {
    feedback::message(ui, Level::Error, words, ui.content_region_avail()[0]);
    tips::last(ui, &Tip::new(words, "Details").note(detail));
}

fn source_label(source: &str) -> &str {
    PRESETS
        .iter()
        .find(|p| p.0 == source)
        .map_or_else(|| setup::source_label(source), |p| p.1)
}

fn shown(ui: &Ui, id: &str, label: &str, value: &str, tip: &str) {
    let tip = Tip::new(label, tip).note(value);
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |width, _| {
        let _skip = touch::passed_by(ui);
        Shown::new(id, tip, value, width).show(ui);
    });
}

fn properties(cx: &mut Cx<'_, '_>) {
    let ui = cx.ui;
    let map = cx.app.session.map_name().map(str::to_owned);
    let level = map.as_deref().map(|map| cx.app.name_of_map(map));
    let package = cx.app.package_name(&cx.app.patch_package(None));
    let facts = hud_properties(cx.app);
    Area::here(ui, cx.room).scroll(ui, "mix-properties-body", |column| {
        let save = column.put(|_| {
            mix_fields(ui, &mut cx.app.sandbox_design.mixer, level.as_deref(), &package, &facts)
        });
        if save {
            name_shown(cx.app);
        }
        column.put(|_| bind_controls(ui, cx.app, map.as_deref()));
    });
}

fn mix_fields(ui: &Ui, mixer: &mut Mixer, level: Option<&str>, package: &str, facts: &[(&str, &str, String)]) -> bool {
    let named = mixer.edit.as_ref().is_some_and(|edit| edit.saved_name.is_some());
    let off = level.is_none().then_some("Open a level first");
    let does = if named { "Renames this mix" } else { "Saves these choices as a mix with this name" };
    let tip = Tip::new("Name", does).key(RETURN);
    let mut save = false;
    Property { id: "mix-name", tip, fixed: true, ..Property::default() }.show(ui, |width, _| {
        save = TextField::new("mix-name", tip, "Name it to save it", width)
            .on_return().off(off).show(ui, &mut mixer.name);
    });
    shown(ui, "mix-level", "Level", level.unwrap_or("No level open"), "The level used for the picture and Try mix");
    shown(ui, "mix-package", "Saves to", package, "The package that holds the saved mixes. Saves to in the toolbar changes it");
    if level.is_some() {
        part_properties(ui, mixer, facts);
    }
    save
}

fn bind_controls(ui: &Ui, app: &mut App, level: Option<&str>) {
    if let Some(name) = app
        .sandbox_design
        .mixer
        .edit
        .as_ref()
        .and_then(Edit::saved_name)
        .map(str::to_owned)
    {
        let bind = Button::new(
            "mix-bind",
            "Use saved mix for…",
            "Chooses where Play uses this saved mix",
        )
        .key(RETURN)
        .show(ui);
        button::fly_out(ui, "mix-target", bind, || {
            let Some(map) = level else { return };
            let mode = app.pairing.modes.get(map);
            for (key, label, asset) in [
                (
                    "package",
                    "Package",
                    Some(format!("package:{}", app.patch_package(None))),
                ),
                (
                    "map",
                    "Map variant",
                    sandbox_library::map_variant_asset(app, map),
                ),
                (
                    "rules",
                    "Game type",
                    sandbox_library::game_type_asset(app, &mode),
                ),
            ] {
                if MenuRow::new(key, label)
                    .does("Uses this mix when playing the selection")
                    .off(
                        asset
                            .is_none()
                            .then_some("Open a saved item from this package first"),
                    )
                    .show(ui)
                    && let Some(id) = asset
                    && let Err(why) = sandbox_library::bind(app, &id, Some(&name))
                {
                    app.sandbox_design
                        .mixer
                        .refuse("Could not attach the mix", why);
                }
            }
        });
    }
}

fn hud_properties(app: &App) -> Vec<(&'static str, &'static str, String)> {
    if app.sandbox_design.mixer.axis != Axis::Hud {
        return Vec::new();
    }
    let Ok(request) = super::load::Request::preview(app, id(app)) else {
        return Vec::new();
    };
    let Some(hud) = app.sandbox_design.live.session(&request).and_then(|session| session.hud()) else {
        return Vec::new();
    };
    let mut facts = Vec::new();
    if let Some(shield) = hud.widgets.iter().find(|widget| super::compare::is_shield(widget))
        && let Some(place) = super::pieces::hold_name(shield)
    {
        facts.push(("mix-hud-shield", "Shield", place.to_owned()));
    }
    if let Some(health) = hud.widgets.iter().find(|widget| widget.inputs() == [17, 0, 0, 0])
        && let Some(place) = super::pieces::hold_name(health)
    {
        facts.push(("mix-hud-health", "Health", place.to_owned()));
    }
    let grenades: Vec<_> = [20, 21, 0x28, 0x29].into_iter()
        .filter(|read| hud.widgets.iter().any(|widget| widget.inputs().contains(read)))
        .collect();
    if !grenades.is_empty() {
        let used = grenades.iter().filter(|&&read| app.hud.state.input(read).0 > 0.0).count();
        facts.push(("mix-hud-grenades", "Grenades", format!("{used} of {} slots in use", grenades.len())));
    }
    facts
}

#[cfg(test)]
pub(crate) fn preview_result(app: &App) -> Option<Result<(), String>> {
    let request = match super::load::Request::preview(app, id(app)) {
        Ok(request) => request,
        Err(why) => return Some(Err(why)),
    };
    Some(app.sandbox_design.live.result(&request)?.as_ref().map(|_| ()).map_err(Clone::clone))
}

fn part_properties(ui: &Ui, mixer: &mut Mixer, facts: &[(&str, &str, String)]) {
    let Some(edit) = &mixer.edit else { return };
    let axis = mixer.axis;
    let mode = mixer.mode;
    let source = edit.choices.source(mode, axis);
    let follows = edit.choices.explicit(mode, axis).is_none();
    let mut open = !mixer.properties_folded;
    form::band(ui, "mix-part", axis.words(), "", &mut open);
    mixer.properties_folded = !open;
    if !open {
        return;
    }
    for (id, label, value) in facts {
        shown(ui, id, label, value, "Read from the current HUD preview");
    }
    let why = if follows { edit.choices.follow_words(mode, axis) } else { axis.does() };
    shown(ui, "mix-source", "Source", source_label(source), why);
    if axis == Axis::Hud {
        for axis in [Axis::Gameplay, Axis::Weapons] {
            shown(
                ui,
                &format!("mix-hud-{}", axis.key()),
                axis.words(),
                source_label(edit.choices.source(mode, axis)),
                axis.does(),
            );
        }
    }
}

/// Change the saved mixes and the mix shown, as one step.
fn change(app: &mut App, before: Option<Kept>, after: Option<Kept>, choices: Choices) -> Result<(), String> {
    let change = Change { package: app.patch_package(None), before, after };
    change.apply(app, false)?;
    let saved_name = change.after.as_ref().map(|mix| mix.name.clone());
    let edit = Edit { original: choices.clone(), choices, saved_name };
    app.sandbox_design.mixer.push(edit, Some(change));
    Ok(())
}

fn choices(app: &App) -> Result<Choices, String> {
    app.sandbox_design.mixer.edit.as_ref().map(|edit| edit.choices.clone()).ok_or_else(|| "Open a level to choose a sandbox mix".into())
}

/// The saved mix that is shown, as the package has it.
fn shown_mix(app: &App) -> Result<Option<Kept>, String> {
    let name = app.sandbox_design.mixer.edit.as_ref().and_then(|edit| edit.saved_name.as_deref());
    name.map(|name| sandbox_library::kept(app, &app.patch_package(None), name)).transpose()
}

/// Save the choices shown as `name`, over a mix that has the name.
pub(crate) fn save_as(app: &mut App, name: &str) -> Result<(), String> {
    if !app.session.is_open() {
        return Err("Open a level to choose a sandbox mix".into());
    }
    sync(app);
    let choices = choices(app)?;
    let mut mix = Kept::new(name, &choices.id())?;
    let over = sandbox_library::list(app)?.into_iter().find(|(saved, _)| saved.eq_ignore_ascii_case(&mix.name));
    let before = over.map(|(saved, _)| sandbox_library::kept(app, &app.patch_package(None), &saved)).transpose()?;
    if let Some(before) = &before {
        mix = Kept { name: mix.name, id: mix.id, ..before.clone() };
    }
    change(app, before, Some(mix), choices)
}

/// Save the changes of the saved mix that is shown.
pub(super) fn save(app: &mut App) -> Result<(), String> {
    match app.sandbox_design.mixer.unsaved().map(str::to_owned) {
        Some(name) => save_as(app, &name),
        None => Ok(()),
    }
}

/// Delete the saved mix `name`. The choices stay when it is the one shown.
pub(crate) fn delete(app: &mut App, name: &str) -> Result<(), String> {
    sync(app);
    let mix = sandbox_library::kept(app, &app.patch_package(None), name)?;
    let choices = choices(app)?;
    let shown = app.sandbox_design.mixer.edit.clone();
    change(app, Some(mix), None, choices)?;
    if let Some(shown) = shown.filter(|edit| edit.saved_name.as_deref() != Some(name)) {
        let mixer = &mut app.sandbox_design.mixer;
        mixer.edit = Some(shown);
        mixer.shown_name();
    }
    Ok(())
}

fn delete_shown(app: &mut App) {
    if let Some(name) = app.sandbox_design.mixer.edit.as_ref().and_then(|edit| edit.saved_name.clone())
        && let Err(why) = delete(app, &name)
    {
        app.sandbox_design.mixer.refuse("Could not delete this mix", why);
    }
}

/// `base`, or `base 2` and up when a mix has that name.
fn free_name(app: &App, base: &str) -> Result<String, String> {
    let taken = sandbox_library::list(app)?;
    let free = |name: &String| !taken.iter().any(|(saved, _)| saved.eq_ignore_ascii_case(name));
    let mut names = std::iter::once(base.to_owned()).chain((2..).map(|n| format!("{base} {n}")));
    Ok(names.find(free).expect("a number is free"))
}

fn add(app: &mut App, base: &str, choices: Choices) -> Result<(), String> {
    let mix = Kept::new(&free_name(app, base)?, &choices.id())?;
    change(app, None, Some(mix), choices)
}

fn new_mix(app: &mut App) {
    if let Err(why) = Choices::parse(NATIVE).and_then(|choices| add(app, "New mix", choices)) {
        app.sandbox_design.mixer.refuse("Could not make a mix", why);
    }
}

fn duplicate(app: &mut App) {
    let shown = id(app);
    let name = app.sandbox_design.mixer.edit.as_ref().and_then(|edit| edit.saved_name.as_deref());
    let name = name.or_else(|| PRESETS.iter().find(|preset| preset.0 == shown).map(|preset| preset.1)).unwrap_or("Mix");
    let base = format!("{name} copy");
    if let Err(why) = choices(app).and_then(|choices| add(app, &base, choices)) {
        app.sandbox_design.mixer.refuse("Could not copy this mix", why);
    }
}

/// Return in the Name field: rename the saved mix that is shown, or save the
/// choices under the name.
fn name_shown(app: &mut App) {
    let name = app.sandbox_design.mixer.name.trim().to_owned();
    if name.is_empty() || !app.session.is_open() {
        app.sandbox_design.mixer.shown_name();
        return;
    }
    let done = shown_mix(app).and_then(|mix| match mix {
        Some(mix) if mix.name == name => Ok(()),
        Some(mix) => {
            let shown = app.sandbox_design.mixer.edit.clone();
            let choices = choices(app)?;
            let renamed = Kept { name: name.clone(), ..mix.clone() };
            change(app, Some(mix), Some(renamed), choices)?;
            // Changes that are not saved yet stay so.
            if let (Some(edit), Some(shown)) = (&mut app.sandbox_design.mixer.edit, shown) {
                edit.original = shown.original;
            }
            Ok(())
        }
        None => choices(app).and_then(|choices| change(app, None, Some(Kept::new(&name, &choices.id())?), choices)),
    });
    if let Err(why) = done {
        app.sandbox_design.mixer.refuse("Could not name this mix", why);
    }
}

enum RowEdit {
    Source(Axis, Option<String>),
    Revert(Axis),
}

pub(crate) fn document(cx: &mut Cx<'_, '_>) {
    sync(cx.app);
    let ui = cx.ui;
    let has_notice = cx.app.sandbox_design.mixer.notice.is_some();
    let mut dock = Dock::new(ui, Area::here(ui, cx.room));
    let message = has_notice.then(|| dock.cut(Edge::Bottom, Len::Is(size::row())));
    let axes = dock.gap(space::edge()).cut(Edge::Bottom, Len::Is(Axis::ALL.len() as f32 * size::PROPERTY));
    let selected_id = id(cx.app);
    dock.rest().draw(ui, |picture| {
        super::mix_picture(cx, &selected_id, picture.size());
        let (min, max) = picture.corners();
        if let Some(carried) = drag::land(ui, min, max, |carried| {
            matches!(&carried.what, Cargo::Entry { of, .. } if of == SAVED_MIX)
                .then(|| Ok("Previews the saved mix".to_owned()))
        }) && let Cargo::Entry { key, .. } = carried.what
            && let Err(why) = select_named(cx.app, &key, Some(carried.name))
        {
            cx.app
                .sandbox_design
                .mixer
                .refuse("Could not preview this mix", why);
        }
    });
    let off = (!cx.app.session.is_open()).then_some("Open a level first");
    let no_squads = cx.app.session.encounters().is_some_and(|encounters| {
        encounters.error.is_none() && encounters.source.squads.is_empty()
    });
    let mut mixer = std::mem::take(&mut cx.app.sandbox_design.mixer);
    let change = axes.draw(ui, |axes| {
        rows(ui, axes.width(), off, no_squads, &mut mixer, || setup::sources(cx.app))
    }).flatten();
    if let Some(change) = change {
        mixer.row_edit(change);
    }
    if let (Some(message), Some(why)) = (message, &mixer.notice) {
        message.draw(ui, |_| notice(ui, why.words, &why.detail));
    }
    cx.app.sandbox_design.mixer = mixer;
}

fn rows(
    ui: &Ui,
    width: f32,
    off: Option<&str>,
    no_squads: bool,
    mixer: &mut Mixer,
    sources: impl Fn() -> Vec<SandboxOffer>,
) -> Option<RowEdit> {
    let edit = mixer.edit.as_ref()?;
    let mode = mixer.mode;
    let mut change = None;
    let baseline = mixer.launched.as_deref().and_then(|id| Choices::parse(id).ok());
    let [names, notes] = size::MATRIX_COLUMNS;
    let own_index = PRESETS.len();
    let choices: [(&str, &str); PRESETS.len() + 1] = std::array::from_fn(|i| match PRESETS.get(i).copied() {
        Some((NATIVE, _, _)) => ("Map", "Uses the level’s own game for this part"),
        Some((_, name, _)) => (name, "Uses this game’s sandbox for this part"),
        None => ("Own…", "Lists installed sandbox sources for this part"),
    });
    let fit = ((width - tabs::switch_width(ui, &choices)) / (names + notes)).clamp(0.0, 1.0);
    let parts = [Len::Is(names * fit), Len::REST, Len::Is(notes * fit)];
    layout::column_wide(ui, width, |column| {
        for axis in Axis::ALL {
            let prefix = format!("mix-row-{}", axis.key());
            let explicit = edit.choices.explicit(mode, axis);
            let source = edit.choices.source(mode, axis);
            let detail = if explicit.is_none() {
                format!(
                    "{} · {}",
                    edit.choices.follow_words(mode, axis),
                    source_label(source)
                )
            } else {
                axis.does().to_owned()
            };
            let mut asks_menu = false;
            column.band(size::PROPERTY, |line| {
                let cells = line.columns(&parts, 0.0);
                let [name, sources_cell, note_cell] = cells[..] else { unreachable!() };
                name.draw(ui, |name| {
                    let hit = Row::new(&prefix, axis.words()).list().icon(axis.icon())
                        .pitch(size::PROPERTY)
                        .selected(mixer.axis == axis, true).does(&detail).show_width(ui, name.width());
                    asks_menu = hit.at.asks_menu(ui);
                    if hit.clicked || hit.at.focused || asks_menu {
                        mixer.axis = axis;
                    }
                });
                sources_cell.stick(Stick::Left, [sources_cell.width(), size::field()]).draw(ui, |cell| {
                    let ids: [String; PRESETS.len() + 1] = std::array::from_fn(|i| {
                        let source = PRESETS.get(i).map_or("own", |(id, _, _)| *id);
                        format!("{prefix}-{source}")
                    });
                    let selected = explicit.map_or(usize::MAX, |source| {
                        PRESETS.iter().position(|(id, _, _)| *id == source).unwrap_or(own_index)
                    });
                    let pick = tabs::named_choices(
                        ui, &prefix, &ids.each_ref().map(String::as_str), &choices,
                        &[off; PRESETS.len() + 1], selected, Some(cell.width()),
                    );
                    let focused = ids.iter().enumerate().find_map(|(i, id)| {
                        let id = ui.get_id(&touch::label(choices[i].0, id)).raw();
                        crate::ui::kit::focus::owns(ui, id).then_some((i, touch::Touch { id, ..Default::default() }))
                    });
                    let (min, max) = cell.corners();
                    asks_menu |= touch::Touch {
                        hovered: ui.is_window_hovered() && ui.is_mouse_hovering_rect(min, max),
                        ..Default::default()
                    }.right_click(ui);
                    let key_pick = focused.and_then(|(i, hit)| {
                        mixer.axis = axis;
                        asks_menu |= hit.menu_key(ui);
                        (off.is_none() && hit.return_pressed(ui)).then_some(i)
                    });
                    let pick = pick.or(key_pick);
                    if let Some(i) = pick {
                        mixer.axis = axis;
                        if let Some((id, _, _)) = PRESETS.get(i) {
                            change = Some(RowEdit::Source(axis, Some((*id).to_owned())));
                        }
                    }
                    let own = &ids[own_index];
                    let open = pick == Some(own_index);
                    if open {
                        mixer.offers = sources();
                    }
                    button::fly_out(ui, own, open, || {
                        change = custom_source(ui, &mixer.offers, mode, axis, explicit, own).or(change.take());
                    });
                });
                let pending = baseline.as_ref().is_some_and(|c| c.source(mode, axis) != source);
                let no_cast = axis == Axis::Characters && no_squads;
                if no_cast || pending || explicit.is_none() {
                    let (note, help) = if no_cast {
                        ("No squads", "The open level’s source has no squads to recast")
                    } else if pending {
                        ("Next load", detail.as_str())
                    } else {
                        ("Follows", detail.as_str())
                    };
                    note_cell.stick(Stick::Left, [note_cell.width(), ui.text_line_height()]).draw(ui, |cell| {
                        let note = crate::ui::kit::words::fit(ui, note, cell.width());
                        crate::ui::kit::words::muted(ui, &note);
                        tips::says(ui, help);
                    });
                }
                if asks_menu {
                    mixer.axis = axis;
                }
                let (min, max) = line.corners();
                let rect = crate::ui::kit::popup_anchor::Rect { min, max };
                if let Some(_menu) = menu::context_at(ui, &prefix, rect, asks_menu) {
                    change = row_menu(ui, mode, axis, edit, off).or(change.take());
                }
            });
        }
    });
    change
}

fn custom_source(ui: &Ui, offers: &[SandboxOffer], mode: Mode, axis: Axis, explicit: Option<&str>, own: &str) -> Option<RowEdit> {
    let mut any = false;
    for offer in offers {
        // Physics is a game's, never a package's.
        if axis == Axis::Physics || PRESETS.iter().any(|p| p.0 == offer.id) || !setup::supports_axis(&offer.id, axis.key()) {
            continue;
        }
        any = true;
        let player = match mode {
            Mode::Multiplayer => offer.multiplayer_player,
            Mode::Campaign => offer.campaign_player,
        };
        let off = (axis == Axis::Players && !player).then_some("This source has no player for this mode");
        if MenuRow::new(&format!("{own}-{}", offer.id), source_label(&offer.id))
            .does("Uses this installed sandbox source")
            .radio(explicit == Some(offer.id.as_str()))
            .off(off)
            .show(ui)
        {
            return Some(RowEdit::Source(axis, Some(offer.id.clone())));
        }
    }
    if !any {
        feedback::message(ui, Level::Info, "No other sources for this part", 204.0);
    }
    None
}

fn row_menu(ui: &Ui, mode: Mode, axis: Axis, edit: &Edit, off: Option<&str>) -> Option<RowEdit> {
    let mut change = None;
    if axis.allows_follow(mode)
        && MenuRow::new("mix-follow", "Follow")
            .does(edit.choices.follow_words(mode, axis))
            .radio(edit.choices.explicit(mode, axis).is_none())
            .off(off)
            .show(ui)
    {
        change = Some(RowEdit::Source(axis, None));
    }
    if MenuRow::new("mix-map", "Map")
        .does("Uses the level’s own sandbox for this part")
        .radio(edit.choices.explicit(mode, axis) == Some(NATIVE))
        .off(off)
        .show(ui)
    {
        change = Some(RowEdit::Source(axis, Some(NATIVE.to_owned())));
    }
    let unchanged = !edit.row_changed(mode, axis);
    if MenuRow::new("mix-revert", "Revert")
        .does("Restores this part from the mix you opened")
        .off(off.or(unchanged.then_some("This part is already as opened")))
        .show(ui)
    {
        change = Some(RowEdit::Revert(axis));
    }
    change
}

#[test]
fn multiplayer_gameplay_edits_preserve_the_campaign_source() {
    let mut edit = Edit::open(
        "mix:hud=halo2,weapons=halo2,vehicles=halo2,bipeds=halo2,gameplay=halo1,campaign=halo2",
        None,
    )
    .unwrap();
    edit.change(
        Mode::Multiplayer,
        RowEdit::Source(Axis::Gameplay, Some("halo3".into())),
    );
    let encoded = Mix::parse(&edit.id()).unwrap();
    assert_eq!(encoded.gameplay, "halo3");
    assert_eq!(encoded.for_campaign().gameplay, "halo1");

    edit.change(Mode::Campaign, RowEdit::Source(Axis::Gameplay, None));
    assert_eq!(
        Mix::parse(&edit.id()).unwrap().for_campaign().gameplay,
        "halo2"
    );
    edit.change(Mode::Campaign, RowEdit::Revert(Axis::Gameplay));
    assert_eq!(
        Mix::parse(&edit.id()).unwrap().for_campaign().gameplay,
        "halo1"
    );
}

#[test]
fn the_physics_row_is_one_value_in_both_modes() {
    let mut edit = Edit::open("halo2", None).unwrap();
    edit.change(Mode::Campaign, RowEdit::Source(Axis::Physics, Some("halo1".into())));
    for mode in [Mode::Multiplayer, Mode::Campaign] {
        assert_eq!(edit.choices.explicit(mode, Axis::Physics), Some("halo1"));
        assert!(edit.row_changed(mode, Axis::Physics) && !Axis::Physics.allows_follow(mode));
        assert_eq!(edit.choices.source(mode, Axis::Vehicles), "halo2", "what appears stays");
    }
    let mix = Mix::parse(&edit.id()).unwrap();
    assert_eq!((mix.for_campaign().physics, mix.for_multiplayer().physics), ("halo1".into(), "halo1".into()));
    // Another part's source leaves the physics as chosen.
    edit.change(Mode::Multiplayer, RowEdit::Source(Axis::Gameplay, Some("halo3".into())));
    assert_eq!(Mix::parse(&edit.id()).unwrap().physics, "halo1");
    edit.change(Mode::Multiplayer, RowEdit::Revert(Axis::Physics));
    assert_eq!(edit.choices.source(Mode::Campaign, Axis::Physics), "halo2");
}

#[test]
fn explicit_map_and_follow_are_distinct_even_with_the_same_preview() {
    let mut mixer = Mixer::default();
    mixer.sync(Some("example".into()), NATIVE.into());
    mixer.mode = Mode::Campaign;
    mixer.row_edit(RowEdit::Source(Axis::Hud, Some(NATIVE.into())));
    mixer.row_edit(RowEdit::Source(Axis::Characters, Some(NATIVE.into())));
    let edit = mixer.edit.as_ref().unwrap();
    assert_eq!(edit.id(), NATIVE);
    assert_eq!(
        edit.choices.explicit(Mode::Campaign, Axis::Hud),
        Some(NATIVE)
    );
    assert_eq!(
        edit.choices.explicit(Mode::Campaign, Axis::Characters),
        Some(NATIVE)
    );

    mixer.step(true);
    let edit = mixer.edit.as_ref().unwrap();
    assert_eq!(
        edit.choices.explicit(Mode::Campaign, Axis::Characters),
        None
    );
    assert_eq!(
        edit.choices.explicit(Mode::Campaign, Axis::Hud),
        Some(NATIVE)
    );
    mixer.step(true);
    assert_eq!(
        mixer
            .edit
            .as_ref()
            .unwrap()
            .choices
            .explicit(Mode::Campaign, Axis::Hud),
        None
    );
    mixer.step(false);
    assert_eq!(
        mixer
            .edit
            .as_ref()
            .unwrap()
            .choices
            .explicit(Mode::Campaign, Axis::Hud),
        Some(NATIVE)
    );
    mixer.row_edit(RowEdit::Revert(Axis::Hud));
    assert!(mixer.redo.is_empty());
}

#[test]
fn selection_and_saved_copy_use_the_draft_without_changing_play_setup() {
    let (temp, session) = crate::play::testing::session("mixer-settings");
    let mut app = App::new();
    app.set_data_root(temp.0.join("data"));
    *app.session = session;
    assert_eq!(id(&app), NATIVE);
    select(&mut app, "halo2").unwrap();
    assert_eq!(id(&app), "halo2");
    assert_eq!(current(&app).sandbox.id(), NATIVE);
    assert!(select(&mut app, "mix:hud=halo1").is_err());
    assert_eq!(id(&app), "halo2");

    app.sandbox_design.mixer.name = " Arena mix ".into();
    name_shown(&mut app);
    assert_eq!(
        sandbox_library::list(&app).unwrap(),
        [("Arena mix".into(), "halo2".into())]
    );
    // A saved mix has its name whichever way it is chosen.
    let ring = "mix:hud=halo1,weapons=native,vehicles=native,bipeds=native,gameplay=native,campaign=native";
    sandbox_library::save(&mut app, "Ring", ring).unwrap();
    select(&mut app, ring).unwrap();
    assert_eq!(app.sandbox_design.mixer.title(), "Ring");
    select(&mut app, NATIVE).unwrap();
    app.sandbox_design.mixer.name = "Arena mix".into();
    name_shown(&mut app);
    assert_eq!(sandbox_library::list(&app).unwrap()[0].1, "halo2");
    assert!(app.sandbox_design.mixer.notice.is_some());

    let requests = app.pairing.requests.len();
    try_mix(&mut app, NATIVE).unwrap();
    assert!(
        matches!(&app.pairing.requests[requests], crate::play::pair::Request::TryMix { setup, .. }
        if setup.sandbox.id() == NATIVE)
    );
    assert_eq!(current(&app).sandbox.id(), NATIVE);
}

#[test]
fn a_saved_mix_is_changed_saved_renamed_copied_and_deleted_with_undo() {
    let (temp, session) = crate::play::testing::session("mixer-saved");
    let mut app = App::new();
    app.set_data_root(temp.0.join("data"));
    *app.session = session;
    let names = |app: &App| sandbox_library::list(app).unwrap().into_iter().map(|(name, _)| name).collect::<Vec<_>>();
    select(&mut app, "halo2").unwrap();
    save_as(&mut app, "Arena").unwrap();
    assert_eq!(app.sandbox_design.mixer.title(), "Arena");
    assert!(app.sandbox_design.unsaved().is_empty());

    app.sandbox_design.mixer.row_edit(RowEdit::Source(Axis::Hud, Some("halo3".into())));
    assert_eq!(app.sandbox_design.unsaved(), ["Arena"]);
    crate::ui::sandbox::save(&mut app).unwrap();
    assert!(app.sandbox_design.unsaved().is_empty());
    assert!(sandbox_library::list(&app).unwrap()[0].1.contains("hud=halo3"));

    app.sandbox_design.mixer.name = "Ring".into();
    name_shown(&mut app);
    assert_eq!(names(&app), ["Ring"]);
    duplicate(&mut app);
    assert_eq!((names(&app), app.sandbox_design.mixer.title()), (vec!["Ring".to_owned(), "Ring copy".into()], "Ring copy"));
    delete_shown(&mut app);
    assert_eq!(names(&app), ["Ring"]);
    new_mix(&mut app);
    assert_eq!((names(&app), id(&app).as_str()), (vec!["New mix".to_owned(), "Ring".into()], NATIVE));

    // New, delete, duplicate and rename, each one step.
    for left in [vec!["Ring"], vec!["Ring", "Ring copy"], vec!["Ring"], vec!["Arena"]] {
        step(&mut app, true);
        assert_eq!(names(&app), left);
    }
    step(&mut app, false);
    assert_eq!(names(&app), ["Ring"]);
}

#[test]
fn source_buttons_and_history_change_the_choices_and_the_properties() {
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::Condition;

    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([900.0, 480.0], 1.0).unwrap();
    let mut mixer = Mixer::default();
    mixer.sync(Some("example".into()), NATIVE.into());
    let frame = |h: &mut Headless, mixer: &mut Mixer| {
        h.draw(|ui| {
            crate::ui::kit::begin_frame(ui);
            ui.window("Sandbox mixer controls")
                .position([0.0, 0.0], Condition::Always)
                .size([880.0, 440.0], Condition::Always)
                .build(|| {
                    if let Some(change) = rows(
                        ui,
                        840.0,
                        None,
                        false,
                        mixer,
                        Vec::new,
                    ) {
                        mixer.row_edit(change);
                    }
                    part_properties(ui, mixer, &[]);
                });
            crate::ui::kit::end_frame(ui);
        })
        .unwrap();
    };
    let click = |h: &mut Headless, mixer: &mut Mixer, target| {
        let (_, at) = h.scene.find(target).unwrap();
        h.mouse(at, false);
        frame(h, mixer);
        h.mouse(at, true);
        frame(h, mixer);
        h.mouse(at, false);
        frame(h, mixer);
        frame(h, mixer);
    };

    frame(&mut h, &mut mixer);
    frame(&mut h, &mut mixer);
    assert!(h.scene.find("Map native###mix-source").is_ok());
    click(&mut h, &mut mixer, "Halo 3###mix-row-hud-halo3");
    assert_eq!(
        mixer
            .edit
            .as_ref()
            .unwrap()
            .choices
            .source(Mode::Multiplayer, Axis::Hud),
        "halo3"
    );
    assert!(h.scene.find("Halo 3###mix-source").is_ok());
    mixer.step(true);
    frame(&mut h, &mut mixer);
    assert_eq!(mixer.edit.as_ref().unwrap().id(), NATIVE);
    assert!(h.scene.find("Map native###mix-source").is_ok());
    mixer.step(false);
    frame(&mut h, &mut mixer);
    assert_eq!(
        mixer
            .edit
            .as_ref()
            .unwrap()
            .choices
            .source(Mode::Multiplayer, Axis::Hud),
        "halo3"
    );
    assert!(h.scene.find("Halo 3###mix-source").is_ok());
}
