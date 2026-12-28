//! Our screens' presentation as data (docs/extensions/game/ui-builder.md "Screens in
//! YAML"): the design system's tokens in `content/ui/design.yaml`
//! ([`DesignDoc`]) and each screen's widgets, texts, places and components
//! in `content/ui/screens/<name>.yaml` ([`ScreenDoc`]). Rust keeps
//! behaviour; it reads these from the `ui` content package, installed at
//! boot ([`docs`]), and the editor swaps a doc it has edited in
//! ([`reload`]).
//!
//! A doc that names a component, token, glyph, layout or slot that doesn't
//! exist is an error ([`DataError`]), never a quiet fallback: the tests
//! load and validate every installed file.

use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, RwLock};

use indexmap::IndexMap;
use serde::Deserialize;

use crate::ui_kit::input::{Glyph, Prompt};

pub mod baked;
pub mod docs;
pub(crate) mod emit;
pub mod export;
mod lines;
pub mod game_links;
pub mod links;
mod present;

pub(crate) use lines::{line_of as line_in, written_twice as key_twice};
pub use emit::to_yaml;
pub use present::{lone_slot, present};

/// What is wrong with a doc, by name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataError {
    /// The file (`design.yaml`, `screens/coop.yaml`).
    pub file: String,
    /// Where in it (`widgets.title.component`), empty for the whole file.
    pub at: String,
    /// Its line, when the doc was read from a file.
    pub line: Option<usize>,
    pub what: String,
}

impl DataError {
    pub fn new(file: &str, at: &str, what: impl Into<String>) -> Self {
        DataError {
            file: file.into(),
            at: at.into(),
            line: None,
            what: what.into(),
        }
    }

    /// The error with the line of `text` that `at` names, or the nearest
    /// line above it that is written.
    fn on_line_of(mut self, text: &str) -> Self {
        self.line = self.line.or_else(|| lines::line_of(text, &self.at));
        self
    }
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "assets/ui/{}", self.file)?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
        }
        if !self.at.is_empty() {
            write!(f, " {}", self.at)?;
        }
        write!(f, ": {}", self.what)
    }
}

impl std::error::Error for DataError {}

// ---- the design system ----

/// `content/ui/design.yaml`: the palette, the fonts by role, spacing, the
/// legend's format and every component's preset.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignDoc {
    /// Named colours, red green blue in 0..1.
    pub palette: IndexMap<String, [f32; 3]>,
    /// Font indices by role (`title`, `body`, `row_controls` ...).
    pub fonts: IndexMap<String, i16>,
    /// Named distances in UI units (row heights, gaps).
    pub spacing: IndexMap<String, i32>,
    /// Named alphas (an unfocused row's text, its frame).
    pub alpha: IndexMap<String, u8>,
    pub legend: LegendFormat,
    /// Each component's preset, by name (`title`, `row.action` ...).
    pub components: IndexMap<String, ComponentDoc>,
}

/// How a legend is written: each prompt's glyphs `glyph_gap` spaces
/// apart, one space, its words (in capitals when `words` is `upper`),
/// prompts `prompt_gap` spaces apart.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LegendFormat {
    pub glyph_gap: usize,
    pub prompt_gap: usize,
    pub words: String,
}

/// A component's preset.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentDoc {
    /// What it is for.
    pub role: String,
    /// A `fonts` key.
    pub font: Option<String>,
    /// A `palette` key.
    pub colour: Option<String>,
    /// `left`, `right` or `centre`.
    pub justify: Option<String>,
    /// Its place when a screen gives none: top-left, UI units.
    pub at: Option<[i16; 2]>,
    pub size: Option<[u16; 2]>,
    /// Its variants: its specimen page's states.
    #[serde(default)]
    pub variants: Vec<String>,
    /// Its specimen page (`design.<name>`), when it has one.
    pub specimen: Option<String>,
    /// The Halo 2 pattern its widgets keep, which the consistency drive
    /// holds them to (`button`: drawn on a list skin's art or as a row,
    /// never bare text; docs/extensions/game/ui-builder.md "Consistency").
    pub pattern: Option<String>,
    /// The widget ids it draws (`button.*`: a prefix and a star), for the
    /// pattern rules.
    #[serde(default)]
    pub ids: Vec<String>,
}

impl ComponentDoc {
    /// Its justification as a view has it.
    pub fn justify(&self) -> crate::ui_kit::view::Justify {
        use crate::ui_kit::view::Justify;
        match self.justify.as_deref() {
            Some("right") => Justify::Right,
            Some("centre") => Justify::Centre,
            _ => Justify::Left,
        }
    }
}

impl DesignDoc {
    /// Parses and validates `design.yaml`.
    pub fn parse(text: &str) -> Result<DesignDoc, DataError> {
        let d: DesignDoc = serde_yaml_ng::from_str(text)
            .map_err(|e| DataError::new("design.yaml", "", e.to_string()))?;
        d.validate()?;
        Ok(d)
    }

    fn validate(&self) -> Result<(), DataError> {
        let err = |at: String, what: String| Err(DataError::new("design.yaml", &at, what));
        for (name, c) in &self.palette {
            if c.iter().any(|v| !(0.0..=1.0).contains(v)) {
                return err(format!("palette.{name}"), "each channel is in 0..1".into());
            }
        }
        if self.legend.words != "upper" && self.legend.words != "as_written" {
            return err("legend.words".into(), "upper or as_written".into());
        }
        for (name, c) in &self.components {
            let at = |field: &str| format!("components.{name}.{field}");
            if let Some(f) = &c.font
                && !self.fonts.contains_key(f)
            {
                return err(at("font"), format!("no font role {f:?} in fonts"));
            }
            if let Some(col) = &c.colour
                && !self.palette.contains_key(col)
            {
                return err(at("colour"), format!("no colour {col:?} in palette"));
            }
            if let Some(j) = &c.justify
                && !matches!(j.as_str(), "left" | "right" | "centre")
            {
                return err(at("justify"), format!("{j:?} is not left, right or centre"));
            }
            if let Some(p) = &c.pattern
                && p != "button"
            {
                return err(at("pattern"), format!("{p:?} is not button"));
            }
            if c.pattern.is_some() && c.ids.is_empty() {
                return err(at("ids"), "a pattern names the widget ids it holds".into());
            }
        }
        Ok(())
    }

    /// Colour `name` of the palette.
    pub fn colour(&self, name: &str) -> Result<[f32; 3], DataError> {
        self.palette.get(name).copied().ok_or_else(|| {
            DataError::new("design.yaml", "palette", format!("no colour {name:?}"))
        })
    }
    /// The font of role `role`.
    pub fn font(&self, role: &str) -> Result<i16, DataError> {
        self.fonts
            .get(role)
            .copied()
            .ok_or_else(|| DataError::new("design.yaml", "fonts", format!("no font role {role:?}")))
    }
    /// Spacing `name`.
    pub fn spacing(&self, name: &str) -> Result<i32, DataError> {
        self.spacing.get(name).copied().ok_or_else(|| {
            DataError::new("design.yaml", "spacing", format!("no spacing {name:?}"))
        })
    }
    /// Component `name`'s preset.
    pub fn component(&self, name: &str) -> Result<&ComponentDoc, DataError> {
        self.components.get(name).ok_or_else(|| {
            DataError::new("design.yaml", "components", format!("no component {name:?}"))
        })
    }
    /// Component `name`'s font and colour as a view carries them.
    pub fn text_style(&self, name: &str) -> Result<(i16, [f32; 3]), DataError> {
        let c = self.component(name)?;
        let at = format!("components.{name}");
        let font = c
            .font
            .as_deref()
            .ok_or_else(|| DataError::new("design.yaml", &at, "a text component names a font"))?;
        let colour = c
            .colour
            .as_deref()
            .ok_or_else(|| DataError::new("design.yaml", &at, "a text component names a colour"))?;
        Ok((self.font(font)?, self.colour(colour)?))
    }
    /// Every palette colour as a view carries it (`[u8; 3]`), by name.
    pub fn palette_rgb(&self) -> Vec<(&str, [u8; 3])> {
        self.palette
            .iter()
            .map(|(n, c)| (n.as_str(), crate::ui_kit::components::rgb(*c)))
            .collect()
    }
}

// ---- a screen ----

/// `content/ui/screens/<name>.yaml`: one screen's presentation. Keys are in
/// the order [`to_yaml`] writes them.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenDoc {
    /// Its name in `crate::ui_kit::screens::NAMES`; the file's stem.
    pub screen: String,
    /// The view it is ([`crate::ui_kit::views`]), which gives its kind, its
    /// layout and the place of everything on it.
    pub view: Option<String>,
    /// The view's options.
    #[serde(default)]
    pub options: crate::ui_kit::views::Options,
    /// The view laid out: what it gave the doc when the doc was read.
    #[serde(skip)]
    pub placed: Option<crate::ui_kit::views::Placed>,
    /// `list`, `dialog`, `code_entry` or `picker`; the view's, when the doc
    /// names one.
    #[serde(default)]
    pub kind: String,
    /// The list's place or the dialog's base, by name ([`LAYOUTS`]).
    pub layout: Option<String>,
    /// `shell` (the game shell), `over` (the opener, as it was),
    /// `screen` (a kit screen of ours, [`ScreenDoc::opener`]) or `none`.
    pub backing: Option<String>,
    /// What the dialog opened over: an opener's name (`main-menu`), or
    /// for `backing: screen` a screen of ours.
    pub opener: Option<String>,
    /// More rows than the list shows is meant.
    #[serde(default)]
    pub scrolls: bool,
    /// Named states: where the focus (and a code's cursor) is.
    #[serde(default)]
    pub states: IndexMap<String, StateDoc>,
    /// A settings dialog's host, header and caller (`layout: settings`
    /// only, docs/extensions/game/ui-builder.md "The settings dialog"): the shared
    /// component lays out its title, header, rows, help and legend, so the
    /// doc gives none of their places.
    pub settings: Option<SettingsDoc>,
    /// Keyed by the view's widget id, in draw order.
    #[serde(default)]
    pub widgets: IndexMap<String, WidgetDoc>,
    /// Fixed rows, by row id (`row.0`).
    #[serde(default)]
    pub rows: IndexMap<String, RowDoc>,
    /// What the list says in place of its rows, by state: `loading`,
    /// `empty` or `failed` ([`crate::ui_kit::views::BLANKS`]).
    #[serde(default)]
    pub blank: IndexMap<String, BlankDoc>,
    /// Kit parts and icons, by an id of the screen's own, where the view
    /// leaves room ([`crate::ui_kit::parts`]).
    #[serde(default)]
    pub parts: IndexMap<String, crate::ui_kit::parts::PartUse>,
    /// A Forge page's rows bound to a property of the thing it shows, by
    /// id (`prop.0`), in order (docs/extensions/forge/forge-map-variants-ui.md, "The
    /// Properties page"). Apart from `rows`, which are fixed by position.
    #[serde(default)]
    pub props: IndexMap<String, PropDoc>,
    /// A row of cards (docs/extensions/game/ui-screens.md, "Cards and the card
    /// row"): a `list` on `layout: moved` with no rows of its own.
    pub cards: Option<CardsDoc>,
    /// A floating menu (docs/extensions/game/ui-screens.md, "The floating menu"): a
    /// `list` on `layout: moved` with `backing: none`, its rows the
    /// block's actions.
    pub floating: Option<FloatingDoc>,
    /// Where the buttons go that Rust presses ([`links`]). A row, a card
    /// or an action that the file has names its own screen.
    #[serde(default)]
    pub links: links::Links,
}

/// What a list says while it has no rows to show.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlankDoc {
    /// The one line in the rows' place.
    pub text: String,
    /// What it means, or what to do about it, in the description.
    pub help: Option<String>,
}

/// A screen's row of cards ([`crate::ui_kit::card`]).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardsDoc {
    /// `row`, `grid` or `carousel` ([`CARD_LAYOUTS`]); the view's, on one
    /// that gives it (`crate::ui_kit::views`).
    #[serde(default)]
    pub layout: String,
    /// The feature source that gives the cards in the game
    /// ([`crate::ui_kit::card::bound`]); the doc's own are the sample.
    pub bind: Option<String>,
    /// The screen A opens on a card that names none.
    pub open: Option<String>,
    /// The cards, by id (`card.0`), in order.
    #[serde(default)]
    pub items: IndexMap<String, CardDoc>,
}

/// One card.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CardDoc {
    pub name: String,
    /// The line under the name: waves, rounds, lives.
    #[serde(default)]
    pub stats: String,
    /// The map whose picture fills the well, by its file's stem; none
    /// draws blueprint lines.
    pub level: Option<String>,
    /// The line under the row while the card has the focus.
    pub help: Option<String>,
    /// The screen A opens on this card.
    pub open: Option<String>,
}

/// The layouts a card row may have.
pub const CARD_LAYOUTS: [&str; 3] = ["row", "grid", "carousel"];

/// A screen's floating menu ([`crate::ui_kit::floating`]).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloatingDoc {
    /// `world` (a point of the world, projected each frame) or a held
    /// point of the screen ([`FLOATING_ANCHORS`]).
    pub anchor: String,
    /// The menu's corner from the anchor's point, `x, y` (Y up).
    pub offset: Option<[i16; 2]>,
    /// A screen anchor on the window's own edge, not the safe area's.
    #[serde(default)]
    pub pinned: bool,
    /// The actions, by id (`action.0`), in order.
    #[serde(default)]
    pub actions: IndexMap<String, FloatActionDoc>,
}

/// One action of a floating menu.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloatActionDoc {
    pub text: String,
    /// What the feature does on A, by name; the menu closes first.
    pub act: Option<String>,
    /// The screen A opens instead.
    pub open: Option<String>,
}

/// The anchors a floating menu may name.
pub const FLOATING_ANCHORS: [&str; 10] = [
    "world",
    "centre",
    "top",
    "bottom",
    "left",
    "right",
    "top-left",
    "top-right",
    "bottom-left",
    "bottom-right",
];

/// A row of a Forge page that is bound to a property of the thing shown:
/// the kinds it is for, the property, what A does and a picker's values.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropDoc {
    /// Its label.
    pub text: String,
    /// Its description, shown while it has the focus.
    pub help: Option<String>,
    /// The kinds of thing it is for ([`PROP_KINDS`]); none is any.
    #[serde(default)]
    pub on: Vec<String>,
    /// The property: a name in `forge::props`, or one of
    /// [`PROP_VIRTUAL`], which are not fields.
    pub prop: String,
    /// What A does: `picker`, `keyboard`, `act` (do it and close), or the
    /// name of a Forge screen.
    pub open: String,
    /// A picker's choices, in order; the choice sent is the index.
    pub values: Option<Vec<String>>,
}

/// The kinds a [`PropDoc`] may be `on`.
pub const PROP_KINDS: [&str; 6] = ["any", "object", "spawner", "starting-point", "goal", "teleporter"];
/// The properties that are not fields of a thing.
pub const PROP_VIRTUAL: [&str; 15] = [
    "coordinates",
    "heading",
    "label",
    "label number",
    "clear label",
    "prefab",
    "games",
    "reset orientation",
    "duplicate",
    "delete",
    "restore original",
    "spawner team",
    "spare clips",
    "weight",
    "place at start",
];

/// A settings dialog's own: which host it sits on, its static header
/// (icon, name, what the window is for), the row elsewhere that opens it
/// and its extra buttons.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsDoc {
    /// `menu` (Quick Options' tag, the main menu's) or `game` (the large
    /// dialog, in the game maps too).
    pub host: String,
    /// The header's icon by its name in `icons.yaml`, one of `mp_games2`'s
    /// ([`crate::ui_kit::dialog::icon::check`]), or `image-N` for an
    /// image added to it in Studio; the menu host only.
    pub icon: Option<String>,
    /// The header's white line: what the window changes. The menu host
    /// only.
    pub name: Option<String>,
    /// The header's line about the window: what it is for. A dialog
    /// opened from a row elsewhere has none of its own: its about line is
    /// that row's help ([`CallerDoc::help`]), so the two always agree.
    pub about: Option<String>,
    /// The row on another screen that opens this one.
    pub caller: Option<CallerDoc>,
    /// Buttons besides the rows' (`X CLEAR FILTERS`).
    #[serde(default)]
    pub actions: Vec<ActionDoc>,
}

impl SettingsDoc {
    /// The header's line about the window: its own, else the caller's
    /// help.
    pub fn about(&self) -> &str {
        match (&self.about, &self.caller) {
            (Some(a), _) => a,
            (None, Some(c)) => &c.help,
            (None, None) => "",
        }
    }
}

/// The row on another screen that opens a settings dialog: its label and
/// its help there (Game Setup's description).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallerDoc {
    pub label: String,
    pub help: String,
}

/// An extra button of a settings dialog: its glyph, its legend words and
/// the binding it runs.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionDoc {
    pub button: String,
    pub words: String,
    pub bind: String,
}

/// The hosts a settings dialog may sit on.
pub const SETTINGS_HOSTS: [&str; 2] = ["menu", "game"];
/// The buttons a settings dialog's extra action may take, by glyph name.
pub const SETTINGS_BUTTONS: [&str; 4] = ["X", "Y", "Start", "Back"];

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateDoc {
    #[serde(default)]
    pub focus: usize,
    pub cursor: Option<usize>,
    /// A card row: percent through the slide that brought the focus here
    /// from the card before it.
    pub slide: Option<u8>,
    /// A floating menu on a world anchor: where the point is projected in
    /// this state, UI units.
    pub point: Option<[i16; 2]>,
    /// The tab that is on, from 0.
    pub tab: Option<usize>,
}

/// One widget: its component and what the screen gives it.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WidgetDoc {
    /// A component of `design.yaml`.
    pub component: Option<String>,
    /// Literal, or a template whose `{slots}` Rust fills ([`fill`]).
    pub text: Option<String>,
    /// Top-left, UI units, origin at the centre, Y up.
    pub at: Option<[i16; 2]>,
    /// Width and height.
    pub size: Option<[u16; 2]>,
    /// A legend's prompts.
    pub prompts: Option<Vec<PromptDoc>>,
    /// Code cells' digits.
    pub digits: Option<String>,
    /// Code cells: the wider gap after this cell.
    pub gap_after: Option<usize>,
    /// An art widget's retail bitmap.
    pub art: Option<ArtDoc>,
}

/// A prompt: its glyph (or glyphs) by name and its words.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct PromptDoc(pub Glyphs, pub String);

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Glyphs {
    One(String),
    Many(Vec<String>),
}

impl Glyphs {
    pub fn names(&self) -> Vec<&str> {
        match self {
            Glyphs::One(g) => vec![g.as_str()],
            Glyphs::Many(gs) => gs.iter().map(String::as_str).collect(),
        }
    }
}

/// A retail screen's bitmap block, as `crate::ui_kit::view::Art::Screen`
/// names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArtDoc {
    pub screen: i16,
    pub pane: u16,
    pub index: u16,
    pub image: i16,
}

/// A fixed row.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowDoc {
    /// `action`, `open`, `value`, `pick`, `info`, `text` or `disabled`
    /// ([`ROW_KINDS`]); empty on a screen whose rows Rust makes and whose
    /// labels alone are here.
    #[serde(default)]
    pub kind: String,
    /// Its label.
    pub text: String,
    /// An info or text row's value.
    pub value: Option<String>,
    /// A value row's choices, and the one shown.
    pub values: Option<Vec<String>>,
    pub current: Option<usize>,
    /// Its description: on a settings dialog, its help under the rows
    /// while it has the focus.
    pub help: Option<String>,
    /// A settings dialog's `value` row over a setting of the store, by key.
    pub setting: Option<String>,
    /// A settings dialog's row whose behaviour a feature registers by
    /// name (`crate::ui_kit::settings::Bindings`).
    pub bind: Option<String>,
    /// What the value picker A opens says about the row; its help when
    /// unset.
    pub explain: Option<String>,
    /// The screen an `open` row opens.
    pub open: Option<String>,
    /// A text row's limit.
    pub max_chars: Option<u16>,
}

/// The kinds a screen doc may be.
pub const KINDS: [&str; 4] = ["list", "dialog", "code_entry", "picker"];
/// Each kind's layouts.
pub const LAYOUTS: [(&str, &[&str]); 4] = [
    ("list", &["controls", "level_select", "moved"]),
    ("dialog", &["settings", "large", "small"]),
    ("code_entry", &["large"]),
    ("picker", &["picker", "large"]),
];
pub const BACKINGS: [&str; 4] = ["shell", "over", "screen", "none"];
pub const ROW_KINDS: [&str; 9] = ["", "action", "open", "value", "pick", "info", "text", "disabled", "heading"];

/// The openers a doc may name.
pub fn opener_named(name: &str) -> Option<crate::ui_kit::view::Opener> {
    use crate::ui_kit::view::Opener;
    Some(match name {
        "main-menu" => Opener::MAIN_MENU,
        "game-setup" => Opener::GAME_SETUP,
        "game-setup.clankers" => Opener::GAME_SETUP_CLANKERS,
        "game-setup.firefight" => Opener::GAME_SETUP_FIREFIGHT,
        "game-setup.forge" => Opener::GAME_SETUP_FORGE,
        "lobby" => Opener::LOBBY,
        "xbox-live-menu" => Opener::XBOX_LIVE_MENU,
        _ => return None,
    })
}

/// The glyph named `name` ([`Glyph::name`]: `A`, `Left`, `LT` ...).
pub fn glyph_named(name: &str) -> Option<Glyph> {
    Glyph::ALL.into_iter().find(|g| g.name() == name)
}

/// A name YAML reads as itself unquoted.
pub fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
        && s.starts_with(|c: char| c.is_ascii_lowercase())
}

impl ScreenDoc {
    /// Parses and validates `screens/<file>.yaml` against `design`.
    pub fn parse(file: &str, text: &str, design: &DesignDoc) -> Result<ScreenDoc, DataError> {
        let path = format!("screens/{file}.yaml");
        if let Some((at, line, first)) = lines::written_twice(text) {
            return Err(DataError {
                line: Some(line),
                ..DataError::new(&path, &at, format!("it is written twice: keep line {first}'s or this one's"))
            });
        }
        let mut d: ScreenDoc = serde_yaml_ng::from_str(text).map_err(|e| DataError {
            line: e.location().map(|l| l.line()),
            ..DataError::new(&path, "", e.to_string())
        })?;
        if d.screen != file {
            return Err(DataError::new(
                &path,
                "screen",
                format!("{:?} is not the file's name", d.screen),
            )
            .on_line_of(text));
        }
        d.expand(design)
            .and_then(|()| d.validate(design))
            .map_err(|e| e.on_line_of(text))?;
        Ok(d)
    }

    fn file(&self) -> String {
        format!("screens/{}.yaml", self.screen)
    }

    /// Every name the doc uses exists: its kind, layout, backing and
    /// opener, each widget's component, glyphs and words, each row's kind.
    pub fn validate(&self, design: &DesignDoc) -> Result<(), DataError> {
        let file = self.file();
        let err = |at: String, what: String| Err(DataError::new(&file, &at, what));
        for (field, value) in [("screen", Some(&self.screen)), ("layout", self.layout.as_ref()), ("backing", self.backing.as_ref()), ("opener", self.opener.as_ref())] {
            if let Some(v) = value
                && !plain(v)
            {
                return err(field.into(), format!("{v:?}: lower case, digits, '.', '-', '_'"));
            }
        }
        if let Err((at, what)) = self.validate_view() {
            return err(at, what);
        }
        if !KINDS.contains(&self.kind.as_str()) {
            return err("kind".into(), format!("{:?} is not one of {KINDS:?}", self.kind));
        }
        let layouts = LAYOUTS
            .iter()
            .find(|(k, _)| *k == self.kind)
            .map(|(_, l)| *l)
            .unwrap_or(&[]);
        match &self.layout {
            Some(l) if !layouts.contains(&l.as_str()) => {
                return err("layout".into(), format!("{l:?}: a {} is one of {layouts:?}", self.kind));
            }
            None => return err("layout".into(), format!("a {} names its layout ({layouts:?})", self.kind)),
            _ => {}
        }
        if let Some(b) = &self.backing
            && !BACKINGS.contains(&b.as_str())
        {
            return err("backing".into(), format!("{b:?} is not one of {BACKINGS:?}"));
        }
        match (self.backing.as_deref(), &self.opener) {
            (Some("over"), Some(o)) if opener_named(o).is_none() => {
                return err("opener".into(), format!("no opener {o:?}"));
            }
            (Some("over" | "screen"), None) => {
                return err("opener".into(), "a dialog over something names it".into());
            }
            (Some("shell" | "none") | None, Some(_)) => {
                return err("opener".into(), "only a backing of over or screen has an opener".into());
            }
            _ => {}
        }
        for (name, w) in &self.widgets {
            let at = |field: &str| format!("widgets.{name}.{field}");
            if name.is_empty() || name.chars().any(char::is_control) {
                return err(format!("widgets.{name}"), "a widget id is a name".into());
            }
            if let Some(c) = &w.component
                && !design.components.contains_key(c)
            {
                return err(at("component"), format!("no component {c:?} in design.yaml"));
            }
            for (i, p) in w.prompts.iter().flatten().enumerate() {
                let names = p.0.names();
                if names.is_empty() {
                    return err(at(&format!("prompts.{i}")), "a prompt has a glyph".into());
                }
                for g in names {
                    if glyph_named(g).is_none() {
                        return err(at(&format!("prompts.{i}")), format!("no glyph {g:?}"));
                    }
                }
                if p.1.trim().is_empty() {
                    return err(at(&format!("prompts.{i}")), "a prompt has words".into());
                }
                if design.legend.words == "upper" && p.1.chars().any(char::is_lowercase) {
                    return err(at(&format!("prompts.{i}")), format!("{:?}: a legend's words are in capitals", p.1));
                }
            }
            if let Some(t) = &w.text {
                slots_of(t).map_err(|what| DataError::new(&file, &at("text"), what))?;
            }
        }
        for (id, r) in &self.rows {
            let at = |field: &str| format!("rows.{id}.{field}");
            let n = id.strip_prefix("row.").and_then(|n| n.parse::<usize>().ok());
            if n.is_none() {
                return err(format!("rows.{id}"), "a row id is row.N".into());
            }
            if !ROW_KINDS.contains(&r.kind.as_str()) {
                return err(at("kind"), format!("{:?} is not one of {ROW_KINDS:?}", r.kind));
            }
            if matches!(r.kind.as_str(), "value" | "pick") && self.settings.is_none() {
                let values = r.values.as_deref().unwrap_or(&[]);
                if values.is_empty() || r.current.is_none_or(|c| c >= values.len()) {
                    return err(at("values"), "a value row has values and a current one among them".into());
                }
            }
            if self.settings.is_none() && (r.setting.is_some() || r.bind.is_some() || r.explain.is_some()) {
                return err(format!("rows.{id}"), "setting, bind and explain are a settings dialog's".into());
            }
            if r.kind == "open" && r.open.is_none() {
                return err(at("open"), "an open row names the screen it opens".into());
            }
            slots_of(&r.text).map_err(|what| DataError::new(&file, &at("text"), what))?;
        }
        for (id, p) in &self.props {
            let at = |field: &str| format!("props.{id}.{field}");
            if id.strip_prefix("prop.").and_then(|n| n.parse::<usize>().ok()).is_none() {
                return err(format!("props.{id}"), "a prop id is prop.N".into());
            }
            slots_of(&p.text).map_err(|what| DataError::new(&file, &at("text"), what))?;
            if !PROP_VIRTUAL.contains(&p.prop.as_str()) && forge::props::prop(&p.prop).is_none() {
                return err(at("prop"), format!("{:?} is no property of forge::props", p.prop));
            }
            if let Some(k) = p.on.iter().find(|k| !PROP_KINDS.contains(&k.as_str())) {
                return err(at("on"), format!("{k:?} is not one of {PROP_KINDS:?}"));
            }
            let screen = crate::ui_kit::screen_registry::is_sheet_screen(&p.open);
            if !screen && !matches!(p.open.as_str(), "picker" | "keyboard" | "act") {
                return err(at("open"), format!("{:?} is neither picker, keyboard, act nor a Forge screen", p.open));
            }
            let values = p.values.as_deref().unwrap_or(&[]);
            if p.open == "picker" && values.is_empty() && p.prop != "heading" {
                return err(at("values"), "a picker row has values".into());
            }
            if p.open != "picker" && !values.is_empty() {
                return err(at("values"), "only a picker row has values".into());
            }
        }
        self.validate_settings(design)?;
        self.validate_primitives()?;
        let rows = self.rows.len();
        let cards = self.cards.as_ref().map(|c| c.items.len());
        let actions = self.floating.as_ref().map(|f| f.actions.len());
        for (name, s) in &self.states {
            if name.is_empty() || name.chars().any(char::is_control) {
                return err(format!("states.{name}"), "a state has a name".into());
            }
            if rows > 0 && s.focus >= rows {
                return err(format!("states.{name}.focus"), format!("focus {} past {rows} rows", s.focus));
            }
            if let Some(n) = cards.or(actions)
                && s.focus >= n
            {
                return err(format!("states.{name}.focus"), format!("focus {} past {n} cards or actions", s.focus));
            }
            if s.slide.is_some_and(|p| cards.is_none() || p > 100) {
                return err(format!("states.{name}.slide"), "a card row's slide, 0 to 100 percent".into());
            }
            if s.point.is_some() && self.floating.as_ref().is_none_or(|f| f.anchor != "world") {
                return err(format!("states.{name}.point"), "only a floating menu on a world anchor has a point".into());
            }
        }
        match links::wrong(&self.screen, &self.links) {
            Some((at, what)) => err(at, what),
            None => Ok(()),
        }
    }

    /// The `cards:` and `floating:` blocks' own rules
    /// (docs/extensions/game/ui-screens.md, "Cards and the card row", "The floating
    /// menu"): each on a moved list with no rows of its own, its ids in
    /// order, its names real.
    fn validate_primitives(&self) -> Result<(), DataError> {
        let file = self.file();
        let err = |at: String, what: String| Err(DataError::new(&file, &at, what));
        let moved = (self.kind.as_str(), self.layout.as_deref()) == ("list", Some("moved"));
        let ordered = |ids: Vec<&String>, prefix: &str| {
            ids.iter()
                .enumerate()
                .find(|(i, id)| id.strip_prefix(prefix).and_then(|n| n.parse::<usize>().ok()) != Some(*i))
                .map(|(_, id)| (*id).clone())
        };
        let named = |v: &Option<String>| v.as_ref().is_none_or(|v| plain(v));
        for (block, on) in [("cards", self.cards.is_some()), ("floating", self.floating.is_some())] {
            if !on {
                continue;
            }
            if !moved {
                return err(block.into(), "only a list on layout: moved has one".into());
            }
            if !self.rows.is_empty() || !self.props.is_empty() {
                return err("rows".into(), format!("a screen with a {block}: block has no rows of its own"));
            }
        }
        if self.cards.is_some() && self.floating.is_some() {
            return err("floating".into(), "a screen is a card row or a floating menu, not both".into());
        }
        if let Some(c) = &self.cards {
            if !CARD_LAYOUTS.contains(&c.layout.as_str()) {
                return err("cards.layout".into(), format!("{:?} is not one of {CARD_LAYOUTS:?}", c.layout));
            }
            if !named(&c.bind) || !named(&c.open) {
                return err("cards".into(), "bind and open are names: lower case, digits, '.', '-', '_'".into());
            }
            if c.items.len() < 2 {
                return err("cards.items".into(), "a card row has two cards or more".into());
            }
            if let Some(most) = crate::ui_kit::card::Layout::named(&c.layout).and_then(|l| l.most())
                && c.items.len() > most
            {
                return err("cards.items".into(), format!("a grid shows {most} cards and does not slide: write fewer, or show them as a row"));
            }
            if let Some(id) = ordered(c.items.keys().collect(), "card.") {
                return err(format!("cards.items.{id}"), "card ids are card.0, card.1, ... in order".into());
            }
            for (id, card) in &c.items {
                let at = |field: &str| format!("cards.items.{id}.{field}");
                if card.name.trim().is_empty() {
                    return err(at("name"), "a card has a name".into());
                }
                if !named(&card.level) {
                    return err(at("level"), "a map's stem: lower case, digits, '.', '-', '_'".into());
                }
                if !named(&card.open) {
                    return err(at("open"), "a screen's name".into());
                }
                for (field, text) in [("name", Some(&card.name)), ("stats", Some(&card.stats)), ("help", card.help.as_ref())] {
                    if let Some(t) = text {
                        slots_of(t).map_err(|what| DataError::new(&file, &at(field), what))?;
                    }
                }
            }
        }
        if let Some(f) = &self.floating {
            if self.backing.as_deref() != Some("none") {
                return err("backing".into(), "a floating menu has backing: none".into());
            }
            if !FLOATING_ANCHORS.contains(&f.anchor.as_str()) {
                return err("floating.anchor".into(), format!("{:?} is not one of {FLOATING_ANCHORS:?}", f.anchor));
            }
            if f.pinned && f.anchor == "world" {
                return err("floating.pinned".into(), "only a screen anchor is pinned".into());
            }
            if f.actions.is_empty() || f.actions.len() > crate::ui_kit::floating::MAX_ACTIONS {
                return err(
                    "floating.actions".into(),
                    format!("a floating menu has 1 to {} actions", crate::ui_kit::floating::MAX_ACTIONS),
                );
            }
            if let Some(id) = ordered(f.actions.keys().collect(), "action.") {
                return err(format!("floating.actions.{id}"), "action ids are action.0, action.1, ... in order".into());
            }
            for (id, a) in &f.actions {
                let at = |field: &str| format!("floating.actions.{id}.{field}");
                if a.text.trim().is_empty() {
                    return err(at("text"), "an action has a label".into());
                }
                if a.act.is_some() == a.open.is_some() {
                    return err(format!("floating.actions.{id}"), "an action names what it does (act) or the screen it opens (open), one of them".into());
                }
                if !named(&a.act) || !named(&a.open) {
                    return err(format!("floating.actions.{id}"), "act and open are names: lower case, digits, '.', '-', '_'".into());
                }
            }
        }
        Ok(())
    }

    /// A settings dialog's own rules (docs/extensions/game/ui-builder.md "The
    /// settings dialog"): the block on `layout: settings` and nowhere
    /// else, a host and a header for it, no place for what the component
    /// places, and each row attached and with its help.
    fn validate_settings(&self, design: &DesignDoc) -> Result<(), DataError> {
        let file = self.file();
        let err = |at: String, what: String| Err(DataError::new(&file, &at, what));
        let on_settings =
            (self.kind.as_str(), self.layout.as_deref()) == ("dialog", Some("settings"));
        let Some(st) = &self.settings else {
            if on_settings {
                return err(
                    "settings".into(),
                    "a settings dialog has a settings: block (its host, header and caller)".into(),
                );
            }
            return Ok(());
        };
        if !on_settings {
            return err("settings".into(), "only a dialog on layout: settings has a settings: block".into());
        }
        for id in self.widgets.keys() {
            if id == "description" || id == "legend" || id.starts_with("header.") || id.starts_with("art.") {
                return err(
                    format!("widgets.{id}"),
                    "the settings component places it (design.yaml components.settings.*); a settings dialog's doc gives no such widget".into(),
                );
            }
        }
        if !SETTINGS_HOSTS.contains(&st.host.as_str()) {
            return err("settings.host".into(), format!("{:?} is not one of {SETTINGS_HOSTS:?}", st.host));
        }
        let menu = st.host == "menu";
        if let Some(w) = self.widget("caption") {
            let (Some(c), Some(text), Some([x, y]), Some([width, height])) = (&w.component, &w.text, w.at, w.size) else {
                return err("widgets.caption".into(), "A caption needs a text style, words, position and size".into());
            };
            if !menu || !c.starts_with("text.") || w.art.is_some() || !slots_of(text).is_ok_and(|slots| slots.is_empty()) {
                return err("widgets.caption".into(), "A menu caption contains plain text in a text style".into());
            }
            design.text_style(c)?;
            if width == 0 || height == 0 || width > 640 || height > 480 || x.checked_add(width as i16).is_none() || y.checked_sub(height as i16).is_none() {
                return err("widgets.caption.size".into(), "Give the caption a positive size up to 640 by 480".into());
            }
        }
        match (&st.icon, menu) {
            (Some(i), true) => {
                if let Err(what) = crate::ui_kit::dialog::icon::check(i) {
                    return err("settings.icon".into(), what);
                }
            }
            (None, true) => {
                return err("settings.icon".into(), "the menu host's header has an icon".into());
            }
            (Some(_), false) => {
                return err(
                    "settings.icon".into(),
                    "the game host has no icon (mp_games2 is in mainmenu.map only)".into(),
                );
            }
            _ => {}
        }
        match (&st.name, menu) {
            (Some(n), true) if n.trim().is_empty() => {
                return err("settings.name".into(), "the header's name says what the window changes".into());
            }
            (None, true) => {
                return err("settings.name".into(), "the menu host's header has a name".into());
            }
            (Some(_), false) => {
                return err("settings.name".into(), "the game host has no name line; its title names it".into());
            }
            _ => {}
        }
        match (&st.about, &st.caller) {
            (Some(_), Some(_)) => {
                return err(
                    "settings.about".into(),
                    "a dialog opened from a row elsewhere says what it is for in that row's help (settings.caller.help); it has no about of its own".into(),
                );
            }
            (None, None) => {
                return err("settings.about".into(), "the header says what the window is for".into());
            }
            (Some(a), None) if a.trim().is_empty() => {
                return err("settings.about".into(), "the header says what the window is for".into());
            }
            _ => {}
        }
        if let Some(c) = &st.caller {
            if c.label.trim().is_empty() {
                return err("settings.caller.label".into(), "the opening row has a label".into());
            }
            if c.help.trim().is_empty() {
                return err("settings.caller.help".into(), "the opening row has a help".into());
            }
        }
        for (i, a) in st.actions.iter().enumerate() {
            let at = |f: &str| format!("settings.actions.{i}.{f}");
            if !SETTINGS_BUTTONS.contains(&a.button.as_str()) {
                return err(
                    at("button"),
                    format!("{:?}: an extra button is one of {SETTINGS_BUTTONS:?} (A and B are the rows' and back)", a.button),
                );
            }
            if a.words.trim().is_empty()
                || (design.legend.words == "upper" && a.words.chars().any(char::is_lowercase))
            {
                return err(at("words"), format!("{:?}: a legend's words, in capitals", a.words));
            }
            if a.bind.trim().is_empty() {
                return err(at("bind"), "an action runs a binding".into());
            }
        }
        let cap_name = if menu { "settings_rows" } else { "settings_game_rows" };
        let cap = usize::try_from(design.spacing(cap_name)?).unwrap_or(0);
        if self.rows.len() > cap {
            return err(
                "rows".into(),
                format!("{} rows; the {} host lays out {cap} (spacing.{cap_name})", self.rows.len(), st.host),
            );
        }
        for (id, r) in &self.rows {
            let at = |field: &str| format!("rows.{id}.{field}");
            if r.help.as_deref().is_none_or(|h| h.trim().is_empty()) {
                return err(at("help"), "a settings row has its help, shown under the rows while it has the focus".into());
            }
            match r.kind.as_str() {
                "value" => match (&r.setting, &r.bind) {
                    (Some(_), Some(_)) => {
                        return err(at("setting"), "a value row is over a setting or a binding, not both".into());
                    }
                    (None, None) => {
                        // A specimen's row: its values and the one shown.
                        let values = r.values.as_deref().unwrap_or(&[]);
                        if values.is_empty() || r.current.is_none_or(|c| c >= values.len()) {
                            return err(
                                at("setting"),
                                "a value row names its setting or binding (a specimen's gives values and current)".into(),
                            );
                        }
                    }
                    _ => {
                        if r.current.is_some() {
                            return err(at("current"), "a bound row's value is its setting's; current is a specimen's".into());
                        }
                    }
                },
                "pick" | "action" => {
                    if r.bind.is_none() {
                        return err(at("bind"), format!("a {} row names its binding", r.kind));
                    }
                }
                "open" => {
                    if r.open.is_none() {
                        return err(at("open"), "an open row names the screen it opens".into());
                    }
                }
                k => {
                    return err(at("kind"), format!("{k:?}: a settings row is value, pick, open or action"));
                }
            }
            if r.kind != "value" && r.setting.is_some() {
                return err(at("setting"), "only a value row is over a setting".into());
            }
        }
        Ok(())
    }

    /// Widget `id`'s doc.
    pub fn widget(&self, id: &str) -> Option<&WidgetDoc> {
        self.widgets.get(id)
    }
    /// Widget `id`'s text with `slots` filled; an error when the doc has
    /// none or a slot isn't given.
    pub fn text(&self, id: &str, slots: &[(&str, &str)]) -> Result<String, DataError> {
        let t = self
            .widget(id)
            .and_then(|w| w.text.as_deref())
            .ok_or_else(|| DataError::new(&self.file(), &format!("widgets.{id}.text"), "missing"))?;
        fill(t, slots).map_err(|what| DataError::new(&self.file(), &format!("widgets.{id}.text"), what))
    }
    /// Widget `id`'s prompts, as the kit's legend takes them.
    pub fn prompts(&self, id: &str) -> Result<Vec<Prompt>, DataError> {
        let w = self.widget(id).ok_or_else(|| {
            DataError::new(&self.file(), &format!("widgets.{id}"), "missing")
        })?;
        Ok(w.prompts
            .iter()
            .flatten()
            .map(|p| {
                let glyphs: Vec<Glyph> = p.0.names().into_iter().filter_map(glyph_named).collect();
                Prompt::new(&glyphs, &p.1)
            })
            .collect())
    }
    /// Row `row`'s label, when the doc has the row.
    pub fn row_text(&self, row: usize) -> Option<&str> {
        self.rows.get(&format!("row.{row}")).map(|r| r.text.as_str())
    }
}

/// The `{slot}` names of template `t`. `{{` and `}}` are a brace.
pub fn slots_of(t: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
            }
            '{' => {
                let mut name = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(c) if c.is_ascii_alphanumeric() || c == '_' => name.push(c),
                        Some(c) => return Err(format!("{c:?} in a slot's name")),
                        None => return Err("a slot is not closed".into()),
                    }
                }
                if name.is_empty() {
                    return Err("an empty slot".into());
                }
                out.push(name);
            }
            '}' => return Err("a '}' that closes no slot".into()),
            _ => {}
        }
    }
    Ok(out)
}

/// Template `t` with each `{slot}` replaced by its value in `slots`; an
/// error names a slot `slots` doesn't give.
pub fn fill(t: &str, slots: &[(&str, &str)]) -> Result<String, String> {
    for s in slots_of(t)? {
        if !slots.iter().any(|(n, _)| *n == s) {
            return Err(format!("slot {{{s}}} is not supplied by the screen"));
        }
    }
    let mut out = t.replace("{{", "\u{0}").replace("}}", "\u{1}");
    for (n, v) in slots {
        out = out.replace(&format!("{{{n}}}"), v);
    }
    Ok(out.replace('\u{0}', "{").replace('\u{1}', "}"))
}

// ---- which screens draw from their doc ----

/// The screens whose presentation is their doc's alone: the game and the
/// editor build them from it ([`crate::ui_kit::screen::KitScreen::new`]).
/// Every other screen's doc is written from its Rust by the converter
/// ([`export`]) and held to it by the equivalence test, until its Rust
/// reads the doc too.
pub const FROM_DOC: [&str; 11] = [
    "kit.example",
    "kit.choices",
    "kit.dialog",
    "kit.dialog.large",
    crate::clankers::SCREEN,
    crate::firefight_options::SCREEN,
    crate::clanker_card::SCREEN,
    crate::h1_options::SCREEN,
    crate::custom_games::browser_filters::SCREEN,
    "layout.dialog.settings",
    "design.row.setting",
];

// ---- where they are, and the loaded set ----

/// A screen doc's path in a checkout: `content/ui/screens/<name>.yaml`.
pub fn path_of(screen: &str) -> PathBuf {
    PathBuf::from("content/ui/screens").join(format!("{screen}.yaml"))
}
/// `design.yaml`'s path in a checkout.
pub fn design_path() -> PathBuf {
    PathBuf::from("content/ui/design.yaml")
}

static DESIGN: LazyLock<Arc<DesignDoc>> =
    LazyLock::new(|| Arc::new(DesignDoc::parse(&docs::installed().design).unwrap_or_else(|e| panic!("{e}"))));

/// The installed design system. Panics with the named error when the
/// file is wrong (the tests load it first).
pub fn design() -> &'static DesignDoc {
    &DESIGN
}

thread_local! {
    static SCOPED_DESIGN: std::cell::RefCell<Option<Arc<DesignDoc>>> =
        const { std::cell::RefCell::new(None) };
}

/// The design used by a screen sample during a package build, or the baked design.
pub fn active_design() -> impl std::ops::Deref<Target = DesignDoc> {
    SCOPED_DESIGN.with(|d| d.borrow().clone()).unwrap_or_else(|| Arc::clone(&DESIGN))
}

/// Runs a screen sample with the design supplied by the package.
pub fn with_design<R>(design: DesignDoc, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Arc<DesignDoc>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCOPED_DESIGN.with(|d| *d.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(SCOPED_DESIGN.with(|d| d.borrow_mut().replace(Arc::new(design))));
    f()
}

/// How many times the baked files have been parsed: once a process.
static BAKED_PARSES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How many times the baked screens have been parsed in this process
/// (one, once any doc was asked for).
pub fn baked_parses() -> usize {
    BAKED_PARSES.load(std::sync::atomic::Ordering::SeqCst)
}

static BAKED: LazyLock<HashMap<&'static str, Arc<ScreenDoc>>> = LazyLock::new(|| {
    BAKED_PARSES.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    docs::installed()
        .screens
        .iter()
        .map(|(name, text)| {
            let doc = ScreenDoc::parse(name, text, design()).unwrap_or_else(|e| panic!("{e}"));
            (name.as_str(), Arc::new(doc))
        })
        .collect()
});

static RELOADED: LazyLock<RwLock<HashMap<String, Arc<ScreenDoc>>>> =
    LazyLock::new(|| RwLock::new(HashMap::new()));

/// Screen `name`'s doc: one the editor reloaded ([`reload`]), else the
/// baked one; `None` for a screen with no doc.
pub fn screen(name: &str) -> Option<Arc<ScreenDoc>> {
    if let Some(d) = SCOPED.with(|s| s.borrow().as_ref().and_then(|m| m.get(name).cloned())) {
        return Some(d);
    }
    if let Some(d) = RELOADED
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .get(name)
    {
        return Some(Arc::clone(d));
    }
    BAKED.get(name).cloned()
}

/// Screen `name`'s doc, or the named error a screen without one is.
pub fn require(name: &str) -> Result<Arc<ScreenDoc>, DataError> {
    screen(name).ok_or_else(|| {
        DataError::new(
            &format!("screens/{name}.yaml"),
            "",
            "the screen has no doc (add it to content/ui/screens and list it in the ui package's screens item)",
        )
    })
}

/// Shows `doc` in place of its screen's baked doc (the editor's edit, or
/// its reload from the checkout), after validating it.
pub fn reload(doc: ScreenDoc) -> Result<(), DataError> {
    doc.validate(design())?;
    RELOADED
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .insert(doc.screen.clone(), Arc::new(doc));
    Ok(())
}

thread_local! {
    /// Docs standing in for their screens on this thread while
    /// [`with_screens`] runs (the editor's unsaved edits).
    static SCOPED: std::cell::RefCell<Option<HashMap<String, Arc<ScreenDoc>>>> =
        const { std::cell::RefCell::new(None) };
}

/// Runs `f` with `docs` in place of their screens' docs on this thread
/// only, so the views `f` makes show them and nothing else sees them.
/// The docs as they were come back when `f` returns or panics.
pub fn with_screens<R>(
    docs: &std::collections::BTreeMap<String, ScreenDoc>,
    f: impl FnOnce() -> R,
) -> R {
    struct Restore(Option<HashMap<String, Arc<ScreenDoc>>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let old = self.0.take();
            SCOPED.with(|s| *s.borrow_mut() = old);
        }
    }
    let mut map = SCOPED.with(|s| s.borrow().clone()).unwrap_or_default();
    for (name, doc) in docs {
        map.insert(name.clone(), Arc::new(doc.clone()));
    }
    let _restore = Restore(SCOPED.with(|s| s.borrow_mut().replace(map)));
    f()
}

/// Screen `name`'s doc as the build baked it, ignoring reloads and
/// [`with_screens`].
pub fn baked(name: &str) -> Option<Arc<ScreenDoc>> {
    BAKED.get(name).cloned()
}

/// Drops every reloaded doc: the baked ones show again.
pub fn forget_reloads() {
    RELOADED.write().unwrap_or_else(|e| e.into_inner()).clear();
}

/// Every screen doc's name, those reloaded and those standing in on this
/// thread too, sorted.
pub fn known() -> std::collections::BTreeSet<String> {
    let mut all: std::collections::BTreeSet<String> = names().into_iter().map(str::to_owned).collect();
    all.extend(RELOADED.read().unwrap_or_else(|e| e.into_inner()).keys().cloned());
    SCOPED.with(|s| all.extend(s.borrow().iter().flat_map(|m| m.keys().cloned())));
    all
}

/// Every baked screen doc's name.
pub fn names() -> Vec<&'static str> {
    docs::installed().screens.iter().map(|(n, _)| n.as_str()).collect()
}

#[cfg(test)]
mod tests;
