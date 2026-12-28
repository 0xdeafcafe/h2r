//! The `ui` subsystem's Rust model (docs/hooking/hooks/feature-engine.md "UI"): our list
//! screens and the rows we add to retail lists, as data over the settings
//! [`Store`].
//!
//! A [`Screen`] is a list of [`Row`]s; [`Screen::rows_from_settings`] takes
//! every user setting whose `Def` names the screen, in its order. An
//! [`Extension`] adds rows after a retail list's own. The [`Model`] answers
//! what the list hooks ask (`layout_glue`): how many rows a list has, which
//! row an index is, the label and value string ids to draw, and what a
//! press does. It owns the string ids of every text it can show, so the
//! locale hook serves them. Presses use the settings store and can offer
//! a value picker without touching guest memory.

use std::ops::Range;
use std::sync::{Arc, OnceLock};

use crate::setting_defs::{GUEST_FRAME, RESOLUTION};
use crate::ui_kit::picker::{self, Pick};
use crate::run_opts::NativeTarget;
use crate::video_screen::resolution;
use settings::{Apply, Def, Resolution, Store, Tier, Value};

/// The text widgets of a list row: label, then value.
pub const LABEL_SLOT: u32 = 0;
pub const VALUE_SLOT: u32 = 1;

/// A list the model has rows for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    /// The retail Settings, Controls list.
    Controls,
    /// The retail Settings list (Player Profiles, Game Variants).
    Settings,
    /// One of our screens, by id.
    Screen(&'static str),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// A setting's label and value. A opens its picker or steps the value.
    Setting(&'static str),
    /// Opens one of our screens.
    Open(&'static str),
    /// Opens the retail page screen on a `goof` page of ours, by its page
    /// id (`content/ui/settings/<page>.yaml`, docs/extensions/game/adding-ui.md,
    /// "Open a settings page from a row").
    Page(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    label: Option<&'static str>,
    /// A bool setting's value as these (on, off) string ids instead of our
    /// own "On" and "Off" (the game's, so they are in the player's
    /// language).
    bool_ids: Option<[u32; 2]>,
    picker: bool,
    /// The values a press offers, of a setting that holds more than its
    /// screen lets the player choose ([`Screen::offer`]); `None` offers
    /// every value.
    offered: Option<&'static [i64]>,
    /// What the list's pane shows while the row is focused.
    help: Option<Help>,
    /// What the row's own screen says under its list while the row is
    /// focused ([`Model::description`]); a setting row with none says its
    /// `Def`'s help.
    description: Option<&'static str>,
}

/// A row's pane: a title, a description and a picture (the id of one of
/// `ui_art::SETTINGS`'s PNGs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Help {
    pub title: &'static str,
    pub text: &'static str,
    pub art: &'static str,
}

/// A row's pane as string ids and an image index ([`Model::pane`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneHelp {
    pub title: u32,
    pub description: u32,
    pub image: Option<i16>,
}

impl Row {
    pub fn setting(key: &'static str) -> Row {
        Row {
            kind: RowKind::Setting(key),
            label: None,
            bool_ids: None,
            picker: false,
            offered: None,
            help: None,
            description: None,
        }
    }

    pub fn open(screen: &'static str) -> Row {
        Row {
            kind: RowKind::Open(screen),
            label: None,
            bool_ids: None,
            picker: false,
            offered: None,
            help: None,
            description: None,
        }
    }

    /// A row named `label` that opens the settings page `page_id`.
    pub fn page(label: &'static str, page_id: u32) -> Row {
        Row {
            kind: RowKind::Page(page_id),
            label: Some(label),
            bool_ids: None,
            picker: false,
            offered: None,
            help: None,
            description: None,
        }
    }

    /// The pane the row shows: `title` over `text`, with `art`'s picture.
    pub fn help(mut self, title: &'static str, text: &'static str, art: &'static str) -> Row {
        self.help = Some(Help { title, text, art });
        self
    }

    /// What the row's screen says under its list while the row is focused.
    pub fn describe(mut self, text: &'static str) -> Row {
        self.description = Some(text);
        self
    }

    /// The row's label: a setting's own label, else the screen id.
    pub fn label(mut self, l: &'static str) -> Row {
        self.label = Some(l);
        self
    }

    pub fn bool_ids(mut self, on: u32, off: u32) -> Row {
        self.bool_ids = Some([on, off]);
        self
    }
}

/// One of our list screens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    pub id: &'static str,
    pub title: &'static str,
    rows: Vec<Row>,
    /// The picture beside its list: the id of one of `ui_art::SETTINGS`'s
    /// PNGs ([`Model::picture_image`]).
    picture: Option<&'static str>,
}

impl Screen {
    pub fn new(id: &'static str) -> Screen {
        Screen {
            id,
            title: id,
            rows: Vec::new(),
            picture: None,
        }
    }

    /// The picture beside the screen's list (`ui_art::SETTINGS`'s `art`).
    pub fn picture(mut self, art: &'static str) -> Screen {
        self.picture = Some(art);
        self
    }

    pub fn title(mut self, t: &'static str) -> Screen {
        self.title = t;
        self
    }

    pub fn row(mut self, r: Row) -> Screen {
        self.rows.push(r);
        self
    }

    /// A row for every `User` setting whose menu names this screen, in
    /// menu order.
    pub fn rows_from_settings(self, defs: &[&'static Def]) -> Screen {
        let menu = self.id;
        self.rows_from_menu(defs, menu)
    }

    /// A row for every `User` setting whose menu names `menu`, in menu
    /// order: a page of a menu that has several (Video's Display page
    /// takes the `video` settings).
    pub fn rows_from_menu(mut self, defs: &[&'static Def], menu: &str) -> Screen {
        let mut mine: Vec<_> = defs
            .iter()
            .filter(|d| d.tier == Tier::User)
            .filter_map(|d| {
                d.menu
                    .filter(|m| m.screen == menu)
                    .map(|m| (m.order, d.key))
            })
            .collect();
        mine.sort();
        self.rows
            .extend(mine.into_iter().map(|(_, k)| Row::setting(k)));
        self
    }

    /// What each setting's row says under the list when it has the focus:
    /// `(key, text)` pairs; a key with no row here is skipped.
    pub fn describe(mut self, texts: &[(&str, &'static str)]) -> Screen {
        for row in &mut self.rows {
            if let RowKind::Setting(k) = row.kind
                && let Some((_, text)) = texts.iter().find(|(key, _)| *key == k)
            {
                row.description = Some(*text);
            }
        }
        self
    }

    /// Open the value picker when the player chooses this setting's row.
    pub fn with_picker(mut self, key: &str) -> Screen {
        if let Some(row) = self.rows.iter_mut().find(|r| {
            matches!(r.kind, RowKind::Setting(k) if k == key)
        }) {
            row.picker = true;
        }
        self
    }

    /// A press on setting `key`'s row chooses among `values` only (a
    /// stepped row goes round them, a picker lists them): the setting holds
    /// values this screen does not offer, such as a Graphics row's whose
    /// stage is not built. A value the row already holds stays shown.
    pub fn offer(mut self, key: &str, values: &'static [i64]) -> Screen {
        if let Some(row) = self.rows.iter_mut().find(|r| {
            matches!(r.kind, RowKind::Setting(k) if k == key)
        }) {
            row.offered = Some(values);
        }
        self
    }

    /// Without the row of setting `key`.
    pub fn without(mut self, key: &str) -> Screen {
        self.rows
            .retain(|r| !matches!(r.kind, RowKind::Setting(k) if k == key));
        self
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }
}

/// Rows added after a retail list's own `retail` rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    pub list: List,
    pub retail: u32,
    rows: Vec<Row>,
}

/// Rows for retail list `list`, which has `retail` rows of its own.
pub fn extend(list: List, retail: u32) -> Extension {
    Extension {
        list,
        retail,
        rows: Vec::new(),
    }
}

impl Extension {
    pub fn row(mut self, r: Row) -> Extension {
        self.rows.push(r);
        self
    }
}

/// What a press did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chosen {
    /// A setting stepped (or was locked); what to log.
    Stepped(String),
    /// Open this screen.
    Open(&'static str),
    /// Open the settings page of ours with this page id: the retail page
    /// screen on the pressing screen's own window and slot, above it, so B
    /// comes back to it (`list_class::open_page`).
    Page(u32),
    /// Open this screen of ours on the pressing screen's own window and
    /// slot, above it, so B comes back to it. [`Chosen::Open`] goes through
    /// `0x149f1e`, which always says window 5: from a lobby's dialog (window
    /// 3) the screen would open under the lobby (docs/extensions/game/skulls.md "Why
    /// the Game Setup row broke").
    Push(&'static str),
    /// Run the screen's own action (`list_class::ListClass::action`), as X
    /// and Start do on a class with one.
    Act,
    /// Make these guest calls, in order, then open a retail screen by its
    /// loader; log the line first.
    Retail {
        line: String,
        calls: Vec<(u32, Vec<GuestArg>)>,
        loader: u32,
    },
    /// Not a row of ours.
    Nothing,
}

/// A guest call's argument for [`Chosen::Retail`]: a value, or the word at
/// a guest address when the call is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestArg {
    Value(u32),
    Load(u32),
}

/// The screens and extensions of a run, over its store.
pub struct Model {
    store: Arc<Store>,
    screens: Vec<Screen>,
    extensions: Vec<Extension>,
    strings: Vec<(u32, String)>,
    native_target: NativeTarget,
    resolution_address: OnceLock<u32>,
}

impl Model {
    /// The model of `screens` and `extensions`. A row for a setting the
    /// store lacks, and a row opening a screen with no rows (or none at
    /// all), are left out. Every text gets a string id from `ids`; more
    /// texts than ids is refused.
    pub fn new(
        store: Arc<Store>,
        screens: Vec<Screen>,
        extensions: Vec<Extension>,
        ids: Range<u32>,
    ) -> Result<Model, String> {
        Self::with_ids(store, screens, extensions, vec![ids])
    }

    /// [`Model::new`] with its string ids from `ranges`, the first used
    /// first.
    pub fn with_ids(
        store: Arc<Store>,
        screens: Vec<Screen>,
        extensions: Vec<Extension>,
        ranges: Vec<Range<u32>>,
    ) -> Result<Model, String> {
        let has_setting = |r: &Row| match r.kind {
            RowKind::Setting(k) => store.def(k).is_some(),
            RowKind::Open(_) | RowKind::Page(_) => true,
        };
        let screens: Vec<Screen> = screens
            .iter()
            .map(|s| Screen {
                rows: s.rows.iter().filter(|r| has_setting(r)).cloned().collect(),
                ..s.clone()
            })
            .collect();
        let keep = |r: &Row| match r.kind {
            RowKind::Setting(k) => store.def(k).is_some(),
            RowKind::Open(id) => screens.iter().any(|s| s.id == id && !s.rows.is_empty()),
            RowKind::Page(_) => true,
        };
        let screens: Vec<Screen> = screens
            .iter()
            .map(|s| Screen {
                rows: s.rows.iter().filter(|r| keep(r)).cloned().collect(),
                ..s.clone()
            })
            .collect();
        let extensions: Vec<Extension> = extensions
            .iter()
            .map(|e| Extension {
                rows: e.rows.iter().filter(|r| keep(r)).cloned().collect(),
                ..e.clone()
            })
            .collect();
        let mut m = Model {
            store,
            screens,
            extensions,
            strings: Vec::new(),
            native_target: Arc::new(|| settings::NativeTarget::windowed(GUEST_FRAME)),
            resolution_address: OnceLock::new(),
        };
        let mut texts: Vec<String> = Vec::new();
        for s in &m.screens {
            texts.push(s.title.into());
        }
        let rows: Vec<Row> = m
            .screens
            .iter()
            .flat_map(|s| s.rows.iter())
            .chain(m.extensions.iter().flat_map(|e| e.rows.iter()))
            .cloned()
            .collect();
        for r in &rows {
            texts.push(m.label(r).into());
            if let Some(h) = r.help {
                texts.push(h.title.into());
                texts.push(h.text.into());
            }
            match r.kind {
                RowKind::Setting(forge::body::KEY) | RowKind::Open(_) | RowKind::Page(_) => {
                    texts.push(String::new())
                }
                RowKind::Setting(k) if k == RESOLUTION.key => {
                    texts.push(resolution::VALUE_SLOT.into())
                }
                RowKind::Setting(_) if r.bool_ids.is_some() => {}
                RowKind::Setting(k) => {
                    let def = m.store.def(k).expect("kept rows have settings");
                    for v in def.values() {
                        texts.push(def.label(v));
                        if def.apply != Apply::Live {
                            texts.push(restart(&def.label(v)));
                        }
                    }
                }
            }
        }
        // A screen's rows say something under its list; a retail list we
        // extend has no place for it.
        let described: Vec<&'static str> = m
            .screens
            .iter()
            .flat_map(|s| s.rows.iter())
            .filter_map(|r| m.description_text(r))
            .collect();
        texts.extend(described.into_iter().map(String::from));
        let mut free = ranges.iter().flat_map(|r| r.clone());
        let room: usize = ranges.iter().map(|r| r.len()).sum();
        for t in texts {
            if m.strings.iter().any(|(_, s)| *s == t) {
                continue;
            }
            let Some(id) = free.next() else {
                return Err(format!(
                    "ui: more texts than the {room} string ids there are"
                ));
            };
            m.strings.push((id, t));
        }
        Ok(m)
    }

    pub fn with_native_target(mut self, native: NativeTarget) -> Self {
        self.native_target = native;
        self
    }

    fn resolution_label(&self) -> Option<String> {
        let r = Resolution::from_value(self.store.get(RESOLUTION.key)?)?;
        Some(resolution::label(r, (self.native_target)()))
    }

    /// Where this model's mutable locale slot was placed in this guest.
    pub fn bind_resolution_slot(&self, addresses: &[(u32, u32)]) {
        let slot = self.id(resolution::VALUE_SLOT);
        if let Some((_, address)) = addresses.iter().find(|(id, _)| *id == slot) {
            let _ = self.resolution_address.set(*address);
        }
    }

    /// The text of string `id` when it changes while a screen is open: the
    /// Resolution value's current label. The string lookup serves it from
    /// here, as it serves the model's other ids.
    pub fn live_text(&self, id: u32) -> Option<String> {
        let slot = self.id(resolution::VALUE_SLOT);
        if slot != 0 && id == slot { self.resolution_label() } else { None }
    }

    /// The changing Resolution text for the main menu's two-column skin.
    pub fn resolution_write(&self) -> Option<(u32, Vec<u8>)> {
        let addr = *self.resolution_address.get()?;
        let mut bytes = self.resolution_label()?.into_bytes();
        debug_assert!(bytes.len() <= resolution::VALUE_SLOT.len());
        bytes.push(0);
        Some((addr, bytes))
    }

    pub fn store(&self) -> &Arc<Store> {
        &self.store
    }

    /// Every string the model can show, by id.
    pub fn strings(&self) -> &[(u32, String)] {
        &self.strings
    }

    /// The text of string `id`, if it is one of the model's.
    pub fn text(&self, id: u32) -> Option<&str> {
        self.strings
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, t)| t.as_str())
    }

    fn id(&self, text: &str) -> u32 {
        self.strings
            .iter()
            .find(|(_, t)| t == text)
            .map_or(0, |(i, _)| *i)
    }

    fn label(&self, r: &Row) -> &'static str {
        match (r.label, &r.kind) {
            (Some(l), _) => l,
            (None, RowKind::Setting(k)) => self.store.def(k).map_or(k, |d| d.label),
            (None, RowKind::Open(id)) => self.screen(id).map_or(id, |s| s.title),
            (None, RowKind::Page(_)) => "Settings",
        }
    }

    /// What row `r` says under its screen's list: its own description,
    /// else its setting's help.
    fn description_text(&self, r: &Row) -> Option<&'static str> {
        r.description.or_else(|| match r.kind {
            RowKind::Setting(k) => self.store.def(k).map(|d| d.help),
            RowKind::Open(_) | RowKind::Page(_) => None,
        })
    }

    /// The string id of what row `index` of our screen `list` says under
    /// the list when it has the focus; `None` for a row with nothing to
    /// say and for a retail list's rows. Takes no lock.
    pub fn description(&self, list: List, index: i16) -> Option<u32> {
        let List::Screen(_) = list else {
            return None;
        };
        let text = self.description_text(self.row(list, index)?)?;
        Some(self.id(text)).filter(|id| *id != 0)
    }

    /// The image of the `settings` bitmap screen `id` shows beside its
    /// list (`ui_art::SETTINGS`); `None` for a screen with no picture.
    pub fn picture_image(&self, id: &str) -> Option<u16> {
        let art = self.screen(id)?.picture?;
        u16::try_from(crate::ui_art::SETTINGS.image(art)?).ok()
    }

    pub fn screen(&self, id: &str) -> Option<&Screen> {
        self.screens.iter().find(|s| s.id == id)
    }

    /// The title's string id of screen `id`.
    pub fn title_id(&self, id: &str) -> Option<u32> {
        self.screen(id).map(|s| self.id(s.title))
    }

    /// The retail lists some extension adds rows to.
    pub fn extended_lists(&self) -> Vec<List> {
        self.extensions.iter().map(|e| e.list).collect()
    }

    /// Our rows of `list`: all of a screen's, or those added to a retail
    /// list.
    pub fn rows(&self, list: List) -> &[Row] {
        match list {
            List::Screen(id) => self.screen(id).map_or(&[], |s| &s.rows),
            List::Controls | List::Settings => self
                .extensions
                .iter()
                .find(|e| e.list == list)
                .map_or(&[], |e| &e.rows),
        }
    }

    /// The row count of `list` when the game builds it with `retail` rows:
    /// a screen's own count, or a retail list's count plus ours (only when
    /// `retail` is the count the extension expects).
    pub fn count(&self, list: List, retail: u32) -> u32 {
        match list {
            List::Screen(_) => self.rows(list).len() as u32,
            List::Controls | List::Settings => {
                match self.extensions.iter().find(|e| e.list == list) {
                    Some(e) if e.retail == retail => retail + e.rows.len() as u32,
                    _ => retail,
                }
            }
        }
    }

    /// Row `index` of `list`, if it is one of ours.
    pub fn row(&self, list: List, index: i16) -> Option<&Row> {
        let base = match list {
            List::Screen(_) => 0,
            List::Controls | List::Settings => self
                .extensions
                .iter()
                .find(|e| e.list == list)
                .map_or(0, |e| i64::from(e.retail)),
        };
        let i = usize::try_from(i64::from(index) - base).ok()?;
        self.rows(list).get(i)
    }

    /// The index of our row of `kind` in `list`.
    pub fn index_of(&self, list: List, kind: &RowKind) -> Option<i16> {
        let base = match list {
            List::Screen(_) => 0,
            List::Controls | List::Settings => self
                .extensions
                .iter()
                .find(|e| e.list == list)
                .map_or(0, |e| e.retail),
        };
        let i = self.rows(list).iter().position(|r| r.kind == *kind)?;
        i16::try_from(base as usize + i).ok()
    }

    /// Row `row` as one line, its label then its value: for a list whose
    /// items have one text (an in-game screen of ours,
    /// `list_class::ingame`). A bool shown with the game's own On and Off
    /// ids reads our "On" and "Off" here. Takes the store's lock: never
    /// call it with guest memory held.
    pub fn line(&self, row: &Row) -> String {
        if row.kind == RowKind::Setting(RESOLUTION.key) {
            return format!(
                "{}: {}",
                self.label(row),
                self.resolution_label().unwrap_or_default()
            );
        }
        let [(_, label), (_, value)] = self.texts(row);
        let text = |id: u32| {
            self.strings
                .iter()
                .find(|(i, _)| *i == id)
                .map(|(_, t)| t.clone())
        };
        let value = match row.bool_ids {
            Some([on, _]) if value == on => Some("On".to_string()),
            Some([_, off]) if value == off => Some("Off".to_string()),
            _ => text(value),
        };
        let label = text(label).unwrap_or_default();
        match value.filter(|v| !v.is_empty()) {
            Some(v) => format!("{label}: {v}"),
            None => label,
        }
    }

    /// The pane of the row at `index` of `list`, when it has one of its
    /// own. Takes no lock.
    pub fn pane(&self, list: List, index: i16) -> Option<PaneHelp> {
        let h = self.row(list, index)?.help?;
        Some(PaneHelp {
            title: self.id(h.title),
            description: self.id(h.text),
            image: match h.art {
                "player-profiles" => Some(0), // The Settings bitmap's first retail image.
                art => crate::ui_art::SETTINGS.image(art),
            },
        })
    }

    /// `(text slot, string id)` for the row's label and value. Takes the
    /// store's lock: never call it with guest memory held.
    pub fn texts(&self, row: &Row) -> [(u32, u32); 2] {
        let label = (LABEL_SLOT, self.id(self.label(row)));
        let value = match row.kind {
            // Settings has one label per row. The profile value is
            // shown by the picker, never by the global setting.
            RowKind::Setting(forge::body::KEY) | RowKind::Open(_) | RowKind::Page(_) => self.id(""),
            RowKind::Setting(k) if k == RESOLUTION.key => self.id(resolution::VALUE_SLOT),
            RowKind::Setting(k) => match (self.store.def(k), self.store.state(k)) {
                (Some(def), Some(st)) => match (row.bool_ids, st.shown.as_bool()) {
                    (Some([on, off]), Some(b)) => {
                        if b {
                            on
                        } else {
                            off
                        }
                    }
                    _ if st.pending => self.id(&restart(&def.label(st.shown))),
                    _ => self.id(&def.label(st.shown)),
                },
                _ => self.id(""),
            },
        };
        [label, (VALUE_SLOT, value)]
    }

    /// A press on a row. The picker commits the selection through the same
    /// store as a stepped row. Never call with guest memory held.
    pub fn press(&self, row: &Row) -> Chosen {
        self.press_for_profile(row, crate::skulls::DEFAULT_PROFILE)
    }

    /// The Settings list supplies the local Forge player's profile. A
    /// profile setting must never step the install-wide value.
    pub(crate) fn press_for_profile(&self, row: &Row, profile: &str) -> Chosen {
        let key = match row.kind {
            RowKind::Setting(forge::body::KEY) => {
                let pick = crate::ui_kit::forge_body::pick(Arc::clone(&self.store), profile.to_owned());
                return picker::offer(pick).map_or(Chosen::Nothing, Chosen::Open);
            }
            RowKind::Open(id) => return Chosen::Open(id),
            RowKind::Page(page) => return Chosen::Page(page),
            RowKind::Setting(key) => key,
        };
        let Some(def) = self.store.def(key) else {
            return Chosen::Nothing;
        };
        if row.picker && let Some(state) = self.store.state(key) && !state.locked {
            let (choices, help): (Vec<(Value, String)>, String) = if key == RESOLUTION.key {
                let native = (self.native_target)();
                let selected = Resolution::from_value(state.shown).expect("validated resolution");
                let choices = resolution::choices(native, selected)
                    .into_iter()
                    .map(|r| (r.value(), resolution::label(r, native)))
                    .collect();
                (choices, resolution::help(native))
            } else {
                let offered = |v: &Value| {
                    row.offered
                        .is_none_or(|o| v.as_int().is_some_and(|i| o.contains(&i)))
                };
                let choices = def
                    .values()
                    .into_iter()
                    .filter(|v| offered(v) || *v == state.shown)
                    .map(|v| (v, def.label(v)))
                    .collect();
                (choices, def.help.into())
            };
            let current = choices.iter().position(|(v, _)| *v == state.shown).unwrap_or(0);
            let (values, labels): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
            let store = Arc::clone(&self.store);
            let set = Arc::new(move |i: usize| match values.get(i) {
                Some(&v) => change_message(def, store.set(key, v)),
                None => format!("{key}: no choice {i}"),
            });
            let pick = Pick::new(self.label(row), labels, current, &help, set);
            if let Some(screen) = picker::offer_list(pick) {
                return Chosen::Open(screen);
            }
        }
        let stepped = match row.offered {
            Some(values) if !values.is_empty() => {
                let now = self.store.state(key).and_then(|s| s.shown.as_int());
                let at = now.and_then(|n| values.iter().position(|v| *v == n));
                let next = values[at.map_or(0, |i| (i + 1) % values.len())];
                self.store.set(key, Value::Int(next))
            }
            _ => self.store.step(key),
        };
        Chosen::Stepped(change_message(def, stepped))
    }
}

fn change_message(def: &Def, result: Result<settings::Outcome, settings::SetError>) -> String {
    match result {
        Ok(outcome) => {
            let mut msg = outcome.describe(def);
            if let Some(e) = outcome.not_saved {
                msg.push_str(&format!("; not saved: {e}"));
            }
            msg
        }
        Err(e) => format!("{}: {e}", def.key),
    }
}

fn restart(label: &str) -> String {
    format!("{label} (restart)")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setting_defs::{ALL, FOV, FPS, HUD_POSITION, LOD_DISTANCE, PAD_SPEAKER};
    use settings::Value;

    fn model(store: Arc<Store>) -> Model {
        let video = Screen::new("video")
            .title("Video")
            .rows_from_settings(&store.defs());
        Model::new(
            store,
            vec![video],
            vec![
                extend(List::Controls, 6)
                    .row(Row::setting(PAD_SPEAKER.key).bool_ids(0xa, 0xb))
                    .row(Row::open("video")),
            ],
            0x100..0x200,
        )
        .unwrap()
    }

    fn text(m: &Model, id: u32) -> &str {
        m.strings()
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, t)| t.as_str())
            .unwrap()
    }

    #[test]
    fn a_screen_from_settings_takes_its_rows_in_menu_order() {
        let m = model(Arc::new(Store::defaults(ALL)));
        let keys: Vec<_> = m
            .rows(List::Screen("video"))
            .iter()
            .map(|r| r.kind.clone())
            .collect();
        assert_eq!(
            keys,
            [
                RowKind::Setting(RESOLUTION.key),
                RowKind::Setting(FPS.key),
                RowKind::Setting(FOV.key),
                RowKind::Setting(HUD_POSITION.key),
                RowKind::Setting(LOD_DISTANCE.key),
                RowKind::Setting(crate::setting_defs::VR_ON_HEADSET.key),
                RowKind::Setting(crate::setting_defs::BACKGROUND_REBUILD.key),
                RowKind::Setting(crate::setting_defs::SOFTEN_FLASHES.key),
            ]
        );
        assert_eq!(
            m.count(List::Screen("video"), 6),
            8,
            "ours, whatever retail says"
        );
        assert_eq!(m.count(List::Controls, 6), 8);
        assert_eq!(m.count(List::Controls, 4), 4, "not the list we extend");
        assert_eq!(m.row(List::Controls, 5), None);
        assert_eq!(
            m.row(List::Controls, 7).unwrap().kind,
            RowKind::Open("video")
        );
        assert_eq!(m.row(List::Controls, 8), None);
        assert_eq!(m.row(List::Screen("video"), -1), None);
        assert_eq!(m.index_of(List::Controls, &RowKind::Open("video")), Some(7));
        assert_eq!(text(&m, m.title_id("video").unwrap()), "Video");
    }

    #[test]
    fn rows_without_a_setting_or_screen_are_left_out() {
        let store = Arc::new(Store::defaults(&[&PAD_SPEAKER]));
        let m = model(store);
        assert!(m.rows(List::Screen("video")).is_empty());
        assert_eq!(m.count(List::Controls, 6), 7, "the speaker row only");
    }

    #[test]
    fn texts_follow_presses_and_say_restart() {
        let m = model(Arc::new(Store::defaults(ALL)));
        let fps = m.row(List::Screen("video"), 1).unwrap().clone();
        let [(0, label), (1, value)] = m.texts(&fps) else {
            panic!()
        };
        assert_eq!((text(&m, label), text(&m, value)), ("Frame Rate", "30"));
        // A live setting: the value in effect changes at once.
        assert_eq!(m.press(&fps), Chosen::Stepped("graphics.fps: 60".into()));
        assert_eq!(text(&m, m.texts(&fps)[1].1), "60");
        assert_eq!(m.store().get(FPS.key), Some(Value::Int(60)));
        // One that waits for the next launch says so.
        let later: &'static Def = Box::leak(Box::new(Def {
            key: "graphics.later",
            apply: Apply::Restart,
            ..FPS.clone()
        }));
        let defs: Vec<&'static Def> = ALL.iter().copied().chain([later]).collect();
        let m = model(Arc::new(Store::defaults(&defs)));
        let row = m
            .rows(List::Screen("video"))
            .iter()
            .find(|r| r.kind == RowKind::Setting(later.key))
            .unwrap()
            .clone();
        assert_eq!(
            m.press(&row),
            Chosen::Stepped("graphics.later: 60 from the next launch".into())
        );
        assert_eq!(text(&m, m.texts(&row)[1].1), "60 (restart)");
        assert_eq!(
            m.store().get(later.key),
            Some(Value::Int(30)),
            "this run keeps its value"
        );
        let speaker = m.row(List::Controls, 6).unwrap().clone();
        assert_eq!(m.texts(&speaker)[1].1, 0xa, "the game's own On");
        m.press(&speaker);
        assert_eq!(m.texts(&speaker)[1].1, 0xb);
        assert_eq!(m.store().get(PAD_SPEAKER.key), Some(Value::Bool(false)));
        let open = m.row(List::Controls, 7).unwrap().clone();
        assert_eq!(m.press(&open), Chosen::Open("video"));
        assert_eq!(text(&m, m.texts(&open)[1].1), "");
        assert_eq!(text(&m, m.texts(&open)[0].1), "Video");
    }

    #[test]
    fn too_many_texts_are_refused() {
        let r = Model::new(
            Arc::new(Store::defaults(ALL)),
            vec![Screen::new("video").rows_from_settings(ALL)],
            vec![],
            0..100,
        );
        assert!(r.err().unwrap().contains("string ids"));
    }

    /// A screen's rows say something under the list: a row's own words,
    /// else its setting's help; a row that opens a screen says what it was
    /// given; a retail list's rows say nothing.
    #[test]
    fn a_row_has_a_description_for_its_own_screen() {
        const FPS_WORDS: &str = "How often the picture is drawn.";
        const OPEN_WORDS: &str = "Opens the other page.";
        let store = Arc::new(Store::defaults(ALL));
        let video = Screen::new("video")
            .rows_from_settings(&store.defs())
            .describe(&[(FPS.key, FPS_WORDS), ("no.such.key", "Never shown.")])
            .row(Row::open("more").describe(OPEN_WORDS))
            .row(Row::page("Page", 7));
        let more = Screen::new("more")
            .rows_from_menu(&store.defs(), "video")
            .picture("picture-video");
        let m = Model::new(
            store,
            vec![video, more],
            vec![extend(List::Controls, 6).row(Row::open("video").describe("Not shown."))],
            0x100..0x200,
        )
        .unwrap();
        let said = |list, row| m.description(list, row).map(|id| text(&m, id).to_owned());
        let video = List::Screen("video");
        assert_eq!(said(video, 1).as_deref(), Some(FPS_WORDS));
        assert_eq!(said(video, 2).as_deref(), Some(FOV.help), "its setting's help");
        assert_eq!(said(video, 6).as_deref(), Some(crate::setting_defs::BACKGROUND_REBUILD.help));
        assert_eq!(said(video, 7).as_deref(), Some(crate::setting_defs::SOFTEN_FLASHES.help));
        assert_eq!(said(video, 8).as_deref(), Some(OPEN_WORDS));
        assert_eq!(said(video, 9), None, "a page row given no words");
        assert_eq!(said(video, 10), None, "no such row");
        assert_eq!(said(List::Controls, 6), None, "a retail list has no place for it");
        assert!(!m.strings().iter().any(|(_, t)| t == "Never shown." || t == "Not shown."));
        // The same settings on another page, by their menu's name.
        let kinds = |l| m.rows(l).iter().map(|r| r.kind.clone()).collect::<Vec<_>>();
        assert_eq!(kinds(List::Screen("more")), kinds(video)[..8]);
        assert_eq!(said(List::Screen("more"), 1).as_deref(), Some(FPS.help));
        // A screen's picture is an image of the `settings` bitmap.
        assert_eq!(
            m.picture_image("more"),
            crate::ui_art::SETTINGS.image("picture-video").map(|i| i as u16)
        );
        assert!(m.picture_image("more").is_some());
        assert_eq!(m.picture_image("video"), None);
        assert_eq!(m.picture_image("nope"), None);
    }

    /// A row that offers some of its setting's values steps round those
    /// only, and from a value it does not offer goes to the first.
    #[test]
    fn a_row_steps_round_the_values_it_offers() {
        use crate::graphics_options::REFLECTIONS;
        let store = Arc::new(Store::defaults(&crate::setting_defs::defs()));
        let page = Screen::new("page")
            .row(Row::setting(REFLECTIONS.key))
            .offer(REFLECTIONS.key, &[0, 1])
            .offer("no.such.key", &[7]);
        let m = Model::new(Arc::clone(&store), vec![page], vec![], 0x100..0x200).unwrap();
        let row = m.row(List::Screen("page"), 0).unwrap().clone();
        let held = || store.get(REFLECTIONS.key).and_then(Value::as_int);
        let shown = || text(&m, m.texts(&row)[1].1).to_owned();
        assert_eq!((held(), shown().as_str()), (Some(0), "Retail"));
        assert!(matches!(m.press(&row), Chosen::Stepped(_)));
        assert_eq!((held(), shown().as_str()), (Some(1), "Planar"));
        m.press(&row);
        assert_eq!(held(), Some(0), "never Full, which the page does not offer");
        // Full from a file or `h2 settings set`: shown, and a press leaves it.
        store.set(REFLECTIONS.key, Value::Int(2)).unwrap();
        assert_eq!(shown(), "Full");
        m.press(&row);
        assert_eq!(held(), Some(0));
    }

    /// A row as one line for the in-game items: label, then value; a
    /// screen row alone; the game's On and Off ids as our words.
    #[test]
    fn a_row_reads_as_one_line() {
        let store = Arc::new(Store::defaults(ALL));
        let m = model(Arc::clone(&store));
        let fov = m.row(List::Screen("video"), 2).unwrap();
        let value = m.texts(fov)[1].1;
        let value = &m.strings().iter().find(|(i, _)| *i == value).unwrap().1;
        assert_eq!(m.line(fov), format!("{}: {value}", FOV.label));
        let open = m.row(List::Controls, 7).unwrap();
        assert_eq!(m.line(open), "Video", "an open row: its label alone");
        let speaker = m.row(List::Controls, 6).unwrap();
        let line = m.line(speaker);
        assert!(line.ends_with(": On") || line.ends_with(": Off"), "{line}");
    }
}
