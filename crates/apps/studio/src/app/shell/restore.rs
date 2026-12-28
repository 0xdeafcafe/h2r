//! Versioned records for the shell's pages. Each record reopens through the
//! page's own model. Paths, tag keys and named rows survive a new process;
//! runtime handles only live in the resolved pages.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{App, Doc, LinkPage, Page, Tab, level_page};
use crate::app::forge_variants::Origin as ForgeOrigin;
use crate::app::frame::{self, Link, Scope};
use crate::app::game_setup::{game_content::Origin, game_type::Lens};
use crate::app::graph::Address;
use crate::app::mixes::MixInput;
use crate::app::source_asset::SourceView;
use crate::app::{Action, Pick};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Record {
    version: u32,
    key: String,
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bench: Option<SavedLink>,
    #[serde(default, skip_serializing_if = "is_false")]
    preview: bool,
    state: State,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct SavedLink {
    address: String,
    lens: String,
    selection: Option<String>,
    map: Option<String>,
}

impl From<&Link> for SavedLink {
    fn from(link: &Link) -> Self {
        Self {
            address: link.address.to_string(),
            lens: link.lens.clone(),
            selection: link.selection.clone(),
            map: match &link.scope {
                Scope::Everywhere => None,
                Scope::Level(map) => Some(map.clone()),
            },
        }
    }
}

impl SavedLink {
    fn link(&self, app: &App) -> Result<Link, String> {
        let address = Address::parse(&self.address)?;
        if let Some(map) = self.map.as_deref()
            && app.loaded_map() != Some(map)
        {
            return Err(format!("its scope is {map}"));
        }
        if !frame::lens_ok(&address, &self.lens) {
            return Err(format!("the {} lens is unavailable", self.lens));
        }
        Ok(Link {
            address,
            lens: self.lens.clone(),
            selection: self.selection.clone(),
            scope: self.map.clone().map_or(Scope::Everywhere, Scope::Level),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum HudSource {
    Map(String),
    Package(String),
    File(PathBuf, String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Screen {
    Native { screen: String, state: String },
    Retail { tag: String, sample: Option<String> },
}

impl From<&Pick> for Screen {
    fn from(pick: &Pick) -> Self {
        match pick {
            Pick::Native { screen, state } => Self::Native {
                screen: screen.clone(),
                state: state.clone(),
            },
            Pick::Retail { tag, sample } => Self::Retail {
                tag: tag.clone(),
                sample: sample.clone(),
            },
        }
    }
}

impl From<Screen> for Pick {
    fn from(pick: Screen) -> Self {
        match pick {
            Screen::Native { screen, state } => Self::Native { screen, state },
            Screen::Retail { tag, sample } => Self::Retail { tag, sample },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum VoiceRow {
    Real(String),
    Made(u64),
    Draft(u64),
}

impl From<&crate::app::voice_lines::Pick> for VoiceRow {
    fn from(pick: &crate::app::voice_lines::Pick) -> Self {
        use crate::app::voice_lines::Pick;
        match pick {
            Pick::Real(tag) => Self::Real(tag.clone()),
            Pick::Made(id) => Self::Made(*id),
            Pick::Draft(id) => Self::Draft(*id),
        }
    }
}

/// Defines the persisted shape, capture and reopen together for each shell
/// document kind. Link and level pages use their existing routes, so adding
/// either needs no new entry. Ordinary tabs fall back to their shell key.
macro_rules! page_records {
    ($($kind:ident $fields:tt version $version:literal
        save($read:ident, $page:pat) $capture:block
        open($write:ident, $key:ident, $saved:pat) $reopen:block
        $(@key $id:pat => $stable:expr;)*
    )+) => {
        page_records!(@enum [] $($kind $fields)+);

        impl State {
            fn capture(app: &App, page: Page) -> Option<Self> {
                Some(match page {
                    $($page => {
                        let $read = app;
                        let _ = $read;
                        $capture
                    })+
                })
            }

            #[allow(unused_variables)]
            fn version(&self) -> u32 {
                match self { $($saved => $version,)+ }
            }

            fn key(&self, app: &App, page: Page) -> String {
                match self {
                    $($($id => $stable,)*)*
                    _ => app.page_key(page),
                }
            }

            fn reopen(self, app: &mut App, key: &str) -> Result<Page, String> {
                let doc = match self {
                    $($saved => {
                        let $write = &mut *app;
                        let $key = key;
                        let _ = (&$write, $key);
                        $reopen
                    })+
                };
                app.sync_tool_tabs(false);
                app.tabs
                    .has(doc)
                    .then_some(Page::Doc(doc))
                    .ok_or_else(|| "its tab did not open".into())
            }
        }
    };
    (@enum [$($decl:tt)*]) => {
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case")]
        enum State { $($decl)* }
    };
    (@enum [$($decl:tt)*] $kind:ident {} $($tail:tt)*) => {
        page_records!(@enum [$($decl)* $kind,] $($tail)*);
    };
    (@enum [$($decl:tt)*] $kind:ident $fields:tt $($tail:tt)*) => {
        page_records!(@enum [$($decl)* $kind $fields,] $($tail)*);
    };
}

page_records! {
    World {
        map: String,
    } version 1
    save(app, Page::World | Page::Doc(Doc::Map)) {
        Self::World {
            map: app.loaded_map().or_else(|| app.loaded_halo1())?.into(),
        }
    }
    open(app, key, Self::World { map }) {
        return (app.loaded_map().or_else(|| app.loaded_halo1()) == Some(map.as_str())
            && app.tabs.has(Doc::Map))
        .then_some(Page::World)
        .ok_or_else(|| format!("{map} did not open"));
    }

    LevelPage {} version 1
    save(app, Page::Scripts | Page::Cinematics | Page::Sky) {
        Self::LevelPage
    }
    open(app, key, Self::LevelPage) {
        let (page, map) = level_page(key).ok_or("unknown level page")?;
        if !app.level_tools() || map.is_some_and(|map| app.loaded_map() != Some(map)) {
            return Err("its level did not open".into());
        }
        let level = app.level_tab_key().ok_or("its level has no key")?;
        if !app
            .tabs
            .level
            .iter()
            .any(|(held, p)| *held == level && *p == page)
        {
            app.tabs.level.push((level, page));
        }
        return Ok(page);
    }

    LinkPage {
        link: SavedLink,
    } version 1
    save(app, Page::Link(page)) {
        // The tab comes with the reading, not with the session.
        if page == LinkPage::GettingReady {
            return None;
        }
        let link = app
            .frame
            .chain
            .current()
            .filter(|l| LinkPage::of(&l.address) == Some(page))
            .or_else(|| {
                app.tabs
                    .links
                    .iter()
                    .find(|(kind, _)| *kind == page)
                    .map(|(_, l)| l)
            })?;
        Self::LinkPage { link: link.into() }
    }
    open(app, key, Self::LinkPage { link }) {
        let link = link.link(app)?;
        let page = LinkPage::of(&link.address).ok_or("unknown link page")?;
        if let Address::Other { kind, rest } = &link.address
            && matches!(
                kind.as_str(),
                crate::app::films::FILM | crate::app::films::SHOT
            )
            && !Path::new(rest).is_file()
        {
            return Err("its capture file is unavailable".into());
        }
        if page.key() != key {
            return Err("the link belongs to a different page".into());
        }
        if let Some((_, held)) = app.tabs.links.iter_mut().find(|(p, _)| *p == page) {
            *held = link;
        } else {
            app.tabs.links.push((page, link));
        }
        return Ok(Page::Link(page));
    }

    LibraryTag {
        link: SavedLink,
    } version 1
    save(app, Page::Tag) {
        Self::LibraryTag {
            link: app.frame.chain.current()?.into(),
        }
    }
    open(app, key, Self::LibraryTag { link }) {
        let link = link.link(app)?;
        if !matches!(link.address, Address::Tag { .. }) {
            return Err("it does not name a tag".into());
        }
        return Ok(Page::Tag);
    }

    Tag {
        map: String,
        asset: String,
        fields: bool,
    } version 1
    save(app, Page::Doc(Doc::Tag(id))) {
        let tag = app.tags.tag(id)?;
        let asset = format!("{}:{}", tags::defs::fourcc_text(tag.group), tag.name);
        Self::Tag {
            map: app.loaded_map()?.into(),
            asset,
            fields: app.as_fields(id),
        }
    }
    open(app, key, Self::Tag { map, asset, fields }) {
        if app.loaded_map() != Some(map.as_str()) {
            return Err(format!("its level {map} did not open"));
        }
        app.sync_tags();
        let (group, name) = asset.split_once(':').ok_or("its tag key is incomplete")?;
        let id = unique(
            app.tags
                .tags()
                .iter()
                .filter(|tag| tags::defs::fourcc_text(tag.group) == group && tag.name == name)
                .map(|tag| tag.id),
        )
        .ok_or("the tag is missing or ambiguous")?;
        if let Some(tag) = app.tags.tag(id)
            && super::kinds::kind(tag.group).editor == super::Editor::Scenario
        {
            return Err("the tag is the level's scenario".into());
        }
        app.tabs.add(Tab {
            doc: Doc::Tag(id),
            map: Some(map),
            item: None,
            item_path: None,
            bench: None,
            preview: false,
        });
        if fields {
            app.fields_only.insert(id);
        }
        Doc::Tag(id)
    }

    Playlists {
        path: Option<PathBuf>,
        opened: bool,
        default: Option<bool>,
        selected: Option<String>,
    } version 1
    save(app, Page::Doc(Doc::Playlists)) {
        let path = app.hoppers.path().map(Path::to_path_buf);
        let default = if path.is_none() && app.hoppers.is_open() {
            let mut blank = hopper_edit::HopperSession::default();
            blank.new_blank();
            if app.hoppers.baseline() == blank.baseline() {
                Some(false)
            } else {
                blank.new_default_set();
                (app.hoppers.baseline() == blank.baseline()).then_some(true)
            }
        } else {
            None
        };
        let selected = app
            .hoppers
            .hoppers()
            .and_then(|h| h.get(app.hopper_selected))
            .map(|h| h.name.clone())
            .filter(|name| !name.is_empty());
        Self::Playlists {
            path,
            opened: app.hoppers.is_open(),
            default,
            selected,
        }
    }
    open(app, key, Self::Playlists { path, opened, default, selected, }) {
        if let Some(path) = path {
            app.hoppers
                .open_path(&path)
                .map_err(|why| why.to_string())?;
        } else if let Some(default) = default {
            if default {
                app.hoppers.new_default_set()
            } else {
                app.hoppers.new_blank()
            }
        } else if opened {
            return Err("its Live playlist source is unavailable".into());
        } else {
            app.tabs.hold(Doc::Playlists);
        }
        app.refresh_playlist_sources();
        if let Some(name) = selected {
            let rows = app.hoppers.hoppers().unwrap_or_default();
            if let Some(at) = unique(
                rows.iter()
                    .enumerate()
                    .filter(|(_, row)| row.name == name)
                    .map(|(at, _)| at),
            ) {
                app.hopper_selected = at;
            } else {
                app.log_only(format!(
                    "Restart: playlist {name:?} is missing or ambiguous"
                ));
            }
        }
        Doc::Playlists
    }

    Ui {
        pick: Option<Screen>,
        selected: Option<String>,
    } version 1
    save(app, Page::Doc(Doc::Ui)) {
        Self::Ui {
            pick: app.ui_screens.pick.as_ref().map(Into::into),
            selected: app.ui_screens.edit.selected.clone(),
        }
    }
    open(app, key, Self::Ui { pick, selected }) {
        app.tabs.hold(Doc::Ui);
        if let Some(screen) = pick {
            let pick = Pick::from(screen);
            app.dispatch(Action::UiPick(pick.clone()));
            if app.ui_screens.pick.as_ref() != Some(&pick) {
                return Err("the screen or state is unavailable".into());
            }
            app.ui_screens.edit.selected = selected.filter(|id| {
                let found = app.ui_screens.shot().is_some_and(|shot| {
                    shot.view
                        .as_ref()
                        .or(shot.retail_view.as_ref())
                        .is_some_and(|view| view.widgets.iter().any(|widget| widget.id == *id))
                }) || app.ui_screens.waiting();
                if !found {
                    app.log_only(format!("Restart: screen widget {id:?} is unavailable"));
                }
                found
            });
        }
        Doc::Ui
    }

    Hud {
        source: Option<HudSource>,
        tag: Option<String>,
        widget: Option<String>,
    } version 1
    save(app, Page::Doc(Doc::Hud)) {
        let session = app.hud.own();
        let source = session.and_then(|hud| {
            let name = &hud.name;
            let packaged = app.packages().iter().find(|entry| entry.label() == *name);
            if hud.source.bytes.is_some() {
                packaged.map(|entry| HudSource::Package(entry.key()))
            } else if hud.source.region.is_some() || hud.source.store.is_some() {
                Some(HudSource::Map(name.clone()))
            } else {
                Some(HudSource::File(hud.source.path.clone(), name.clone()))
            }
        });
        let tag = session
            .and_then(|s| s.entry(s.current?))
            .map(|entry| entry.name.clone());
        let widget = session
            .and_then(|s| s.hud()?.widget(app.hud.selected?))
            .map(|w| w.name.clone())
            .filter(|w| !w.is_empty());
        Self::Hud {
            source,
            tag,
            widget,
        }
    }
    open(app, key, Self::Hud { source, tag, widget, }) {
        if let Some(source) = source {
            match source {
                HudSource::Map(map) => app.hud_open_map(&map),
                HudSource::Package(package) => app.hud_open_package(&package),
                HudSource::File(path, name) => {
                    let source = app.hud_source(scenario_edit::MapSource::file(path));
                    app.hud
                        .open(&name, None, None, || {
                            hud_edit::HudSession::open(source, &name)
                        })
                        .map_err(|why| why.to_string())?;
                }
            }
            if app.hud.own().is_none() {
                return Err("its HUD map is unavailable".into());
            }
            if let Some(name) = tag {
                let found = app
                    .hud
                    .own()
                    .and_then(|s| unique(s.huds.iter().filter(|h| h.name == name).map(|h| h.id)));
                if let Some(id) = found {
                    app.hud.pick(id).map_err(|why| why.to_string())?;
                    if let Some(widget) = widget {
                        app.hud.selected = app.hud.own().and_then(|s| s.hud()).and_then(|hud| {
                            unique(
                                hud.widgets
                                    .iter()
                                    .filter(|w| w.name == widget)
                                    .map(|w| w.key),
                            )
                        });
                        if app.hud.selected.is_none() {
                            app.log_only(format!(
                                "Restart: HUD widget {widget:?} is missing or ambiguous"
                            ));
                        }
                    }
                } else {
                    app.log_only(format!("Restart: HUD {name:?} is missing or ambiguous"));
                }
            }
        } else {
            app.tabs.hold(Doc::Hud);
        }
        Doc::Hud
    }

    Rules {
        path: Option<PathBuf>,
        starter: Option<String>,
        lens: String,
        cursor: usize,
        text_mark: String,
        preset: Option<String>,
    } version 1
    save(app, Page::Doc(Doc::Rules)) {
        Self::Rules {
            path: app.rules.path.clone(),
            starter: app
                .rules
                .path
                .is_none()
                .then(|| app.game_type_key())
                .flatten(),
            lens: app.game_setup.game_type.lens.word().into(),
            cursor: app.rules.cursor,
            text_mark: text_mark(&app.rules.text),
            preset: app.game_setup.presets.selected.clone(),
        }
    }
    open(app, key, Self::Rules { path, starter, lens, cursor, text_mark: mark, preset }) {
        let lens = Lens::of(&lens).ok_or("unknown game type lens")?;
        if let Some(path) = path {
            app.rules.open_path(&path)?;
        } else if let Some(starter) = starter {
            app.rules.open_starter(&starter)?;
        } else {
            app.rules.opened = true;
        }
        app.game_setup.game_type.lens = lens;
        if app.rules.text.is_char_boundary(cursor) && text_mark(&app.rules.text) == mark {
            app.rules.cursor = cursor;
            app.rules.want_cursor = Some(cursor);
        }
        app.game_setup.presets.selected = preset.filter(|name| {
            let found = app
                .presets_listed()
                .iter()
                .any(|preset| preset.name == *name);
            if !found {
                app.log_only(format!("Restart: game type preset {name:?} is unavailable"));
            }
            found
        });
        Doc::Rules
    }
    @key Self::Rules { .. } => "rules".into();

    Voice {
        id: String,
        setup: bool,
        view: String,
        find: String,
        all: bool,
        selected: Option<VoiceRow>,
    } version 1
    save(app, Page::Doc(Doc::Voice)) {
        let voice = &app.voices;
        Self::Voice {
            id: voice.doc.clone()?,
            setup: voice.pane == crate::app::voices::Pane::Setup,
            view: voice.view.shown.id().into(),
            find: voice.view.find.clone(),
            all: voice.view.all,
            selected: voice.view.picked.as_ref().map(Into::into),
        }
    }
    open(app, key, Self::Voice { id, setup, view, find, all, selected, }) {
        use crate::app::{voice_lines::Shown, voices::Pane};
        app.open_voice(&id);
        if app.voices.doc.as_deref() != Some(id.as_str()) {
            return Err("the voice is unavailable".into());
        }
        let shown = Shown::parse(&view).ok_or("unknown voice filter")?;
        let had_pick = selected.is_some();
        let picked = selected.and_then(|selected| {
            app.voice_rows(&id, shown, &find)
                .ok()?
                .into_iter()
                .find(|row| VoiceRow::from(&row.pick) == selected)
                .map(|row| row.pick)
        });
        if had_pick && picked.is_none() {
            app.log_only("Restart: the selected voice line is unavailable");
        }
        // Teach comes back as the lines: what it learnt is on the disk.
        app.voices.pane = if setup { Pane::Setup } else { Pane::Lines };
        app.voices.view = crate::app::voice_lines::View {
            shown,
            find,
            all,
            picked,
        };
        Doc::Voice
    }

    Forge {
        store: Option<(String, String)>,
        package: Option<String>,
        path: Option<PathBuf>,
        selected: Option<String>,
        selection: Vec<String>,
    } version 1
    save(app, Page::Doc(Doc::Forge)) {
        let open = app.forge_variants.open.as_ref()?;
        let (store, package, path) = match &open.origin {
            ForgeOrigin::Store => (Some((open.map.clone(), open.file.clone())), None, None),
            ForgeOrigin::Item { path, .. } => (None, open.package().map(str::to_owned), path.clone()),
        };
        Self::Forge {
            store,
            package,
            path,
            selected: open.selected.clone(),
            selection: open.selection.clone(),
        }
    }
    open(app, key, Self::Forge { store, package, path, selected, selection }) {
        if let Some((map, file)) = store {
            app.open_forge_variant(&map, &file);
        } else if let (Some(package), Some(path)) = (package, path) {
            let root = crate::app::package_doc::package_dir(&app.data_root(), &package)?;
            let rel = path
                .strip_prefix(root)
                .map_err(|_| "the variant is outside its package")?;
            let manifest = crate::app::package_doc::manifest_of(&app.data_root(), &package)
                .map_err(|e| e.to_string())?;
            let then = unique(
                manifest
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| {
                        item.kind == content::package::Kind::MapVariant
                            && item.source.as_deref().is_some_and(|source| Path::new(source) == rel)
                    })
                    .map(|(at, _)| at),
            )
            .ok_or("the variant is missing or ambiguous in its package")?;
            app.open_page(&format!("item:{package}:{then}"))?;
        } else {
            return Err("the variant's source is unavailable".into());
        }
        let open = app
            .forge_variants
            .open
            .as_mut()
            .ok_or("the variant did not open")?;
        let stable = crate::app::forge_variants::things(&open.doc)
            .into_iter()
            .filter(|thing| !thing.removed)
            .map(|thing| crate::app::forge_variants::target_text(thing.target))
            .filter(|id| id.starts_with("added:"))
            .collect::<Vec<_>>();
        let missed = selected
            .iter()
            .chain(selection.iter())
            .any(|id| !stable.contains(id));
        open.selected = selected.filter(|id| stable.contains(id));
        open.selection = selection
            .into_iter()
            .filter(|id| stable.contains(id))
            .collect();
        if missed {
            app.log_only("Restart: some Forge placements had no stable identity in the saved variant");
        }
        Doc::Forge
    }

    Skulls {
        source: Option<(String, String)>,
        selected: Option<String>,
    } version 1
    save(app, Page::Doc(Doc::Skulls)) {
        let page = &app.game_setup.skulls;
        let source = page
            .source
            .as_ref()
            .map(|s| (s.package.clone(), s.path.clone()));
        let selected = crate::app::game_setup::skulls::cards(&page.set)
            .get(page.selected)
            .map(|card| card.key.to_owned());
        Self::Skulls { source, selected }
    }
    open(app, key, Self::Skulls { source, selected }) {
        if let Some((package, path)) = source {
            app.skulls_open(&package, &path)
                .map_err(|why| why.to_string())?;
        }
        let page = &mut app.game_setup.skulls;
        if let Some(key) = selected {
            if let Some(card) = crate::app::game_setup::skulls::cards(&page.set)
                .into_iter()
                .find(|c| c.key == key)
            {
                page.selected = card.index;
            } else {
                app.log_only(format!("Restart: skull {key:?} is unavailable"));
            }
        }
        app.tabs.hold(Doc::Skulls);
        Doc::Skulls
    }

    Campaigns {
        source: Option<(String, String)>,
        selected: Option<String>,
    } version 1
    save(app, Page::Doc(Doc::Campaigns)) {
        let page = &app.game_setup.campaign;
        Self::Campaigns {
            source: page.source.clone(),
            selected: page
                .selected
                .and_then(|n| page.missions.get(n))
                .map(|mission| mission.map.clone()),
        }
    }
    open(app, key, Self::Campaigns { source, selected }) {
        if let Some((package, path)) = source {
            app.campaign_open(&package, &path)
                .map_err(|why| why.to_string())?;
        }
        let page = &mut app.game_setup.campaign;
        let had_pick = selected.is_some();
        page.selected = selected.and_then(|map| {
            unique(
                page.missions
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| m.map == map)
                    .map(|(at, _)| at),
            )
        });
        if had_pick && page.selected.is_none() {
            app.log_only("Restart: the selected campaign mission is missing or ambiguous");
        }
        app.tabs.hold(Doc::Campaigns);
        Doc::Campaigns
    }

    GameContent {
        query: String,
        origin: Option<String>,
        selected: Option<GameContentItem>,
    } version 1
    save(app, Page::Doc(Doc::GameContent)) {
        Self::GameContent {
            query: app.game_setup.content_query.clone(),
            origin: app.game_setup.content_origin.map(|o| o.word().to_owned()),
            selected: app.game_setup.content_selected.as_ref().and_then(|id| {
                let row = app
                    .game_setup
                    .rows
                    .as_ref()?
                    .iter()
                    .find(|row| row.id == *id)?;
                game_content_item(row)
            }),
        }
    }
    open(app, key, Self::GameContent { query, origin, selected }) {
        app.game_setup.hub = true;
        app.game_setup.content_query = query;
        app.game_setup.content_origin = origin.as_deref().and_then(Origin::of);
        if let Some(selected) = selected {
            app.game_setup.content_selected = unique(
                app.game_content_rows()
                    .into_iter()
                    .filter(|row| game_content_item(row).as_ref() == Some(&selected))
                    .map(|row| row.id),
            );
            if app.game_setup.content_selected.is_none() {
                app.log_only("Restart: the selected game type is missing or ambiguous");
            }
        }
        Doc::GameContent
    }

    Package {
        id: String,
        selected: Option<(String, Option<String>, Option<String>)>,
    } version 1
    save(app, Page::Doc(Doc::Package)) {
        Self::Package {
            id: app.package_document.id()?.into(),
            selected: package_selection(app),
        }
    }
    open(app, key, Self::Package { id, selected }) {
        app.open_package_document(&id);
        if app.package_document.id() != Some(id.as_str()) {
            return Err("the package is unavailable".into());
        }
        if let Some(selected) = selected {
            app.package_document.picked_item = app
                .package_document
                .read
                .as_ref()
                .and_then(|v| v["items"].as_array())
                .and_then(|items| {
                    unique(
                        items
                            .iter()
                            .filter(|row| item_identity(row).as_ref() == Some(&selected)),
                    )
                })
                .and_then(|row| row["asset"].as_str())
                .map(str::to_owned);
            if app.package_document.picked_item.is_none() {
                app.log_only("Restart: the selected package item is missing or ambiguous");
            }
        }
        Doc::Package
    }

    SourceAsset {
        package: String,
        asset: String,
        source: Option<String>,
    } version 1
    save(app, Page::Doc(doc @ Doc::SourceAsset(_))) {
        let open = app.source_asset(doc)?;
        let source = match &open.view {
            SourceView::Picture(path) => Some(path.clone()),
            SourceView::VrGrip(grip) => Some(grip.source_path().into()),
            _ => None,
        };
        Self::SourceAsset {
            package: open.package.clone(),
            asset: open.asset(),
            source,
        }
    }
    open(app, key, Self::SourceAsset { package, asset, source, }) {
        open_source(app, &package, &asset, source.as_deref())?
    }
    @key Self::SourceAsset { package, asset, source } => format!("source:{package}:{}", source.as_deref().unwrap_or(asset));

    Material {
        path: Option<PathBuf>,
        graph: Option<String>,
    } version 1
    save(app, Page::Doc(Doc::Material(id))) {
        let graph = app.shader_graphs.get(id).ok()?;
        Self::Material {
            path: graph.path.clone(),
            graph: (graph.path.is_none() && !graph.is_changed())
                .then(|| graph.text().ok())
                .flatten(),
        }
    }
    open(app, key, Self::Material { path, graph }) {
        let id = match (path, graph) {
            (Some(path), _) => app.shader_graphs.load(&path)?,
            (None, Some(graph)) => app.shader_graphs.restore_graph(&graph)?,
            _ => return Err("the graph has no source".into()),
        };
        Doc::Material(id)
    }
    @key Self::Material { path: Some(path), .. } => format!("material:{}", path.display());
    @key Self::Material { graph: Some(graph), .. } => format!("material:untitled:{}", text_mark(graph));

    Sound {
        path: Option<PathBuf>,
        input: Option<MixInput>,
        empty: bool,
        head: u64,
        repeat: bool,
        picked: Vec<u64>,
        lane: Option<u64>,
    } version 1
    save(app, Page::Doc(Doc::Sound(id))) {
        let mix = app.mixes.get(id).ok()?;
        Self::Sound {
            path: mix.path.clone(),
            input: mix.opened_from.clone(),
            empty: mix.project().tracks.is_empty() && !mix.is_changed(),
            head: app.mix_head(id),
            repeat: mix.repeat,
            picked: mix.picked.clone(),
            lane: mix.lane,
        }
    }
    open(app, key, Self::Sound { path, input, empty, head, repeat, picked, lane }) {
        let id = match (path, input) {
            (Some(path), _) | (None, Some(MixInput::File(path))) => app.mix_open(&path)?,
            (None, Some(MixInput::Package { id, path })) => app.mix_open_item(&id, &path)?,
            (None, None) if empty => app.mix_new(),
            (None, None) => return Err("the sound has no saved project or durable source".into()),
        };
        let mix = app.mixes.get_mut(id)?;
        mix.head = head.min(mix.project().end());
        mix.repeat = repeat;
        let count = picked.len();
        mix.picked = picked
            .into_iter()
            .filter(|id| {
                mix.project()
                    .tracks
                    .iter()
                    .any(|track| track.clips.iter().any(|clip| clip.id == *id))
            })
            .collect();
        mix.lane = lane.filter(|id| mix.project().tracks.iter().any(|track| track.id == *id));
        if mix.picked.len() != count || mix.lane != lane {
            app.log_only("Restart: some selected sound tracks or clips are unavailable");
        }
        Doc::Sound(id)
    }
    @key Self::Sound { path: Some(path), .. } => format!("mix:{}", path.display());
    @key Self::Sound { input: Some(MixInput::File(path)), .. } => format!("mix-file:{}", path.display());
    @key Self::Sound { input: Some(MixInput::Package { id, path }), .. } => format!("mix-package:{id}:{path}");
    @key Self::Sound { empty: true, .. } => "mix:untitled".to_owned();

    Asset {
        package: String,
        name: String,
        step: String,
        only: bool,
    } version 1
    save(app, Page::Doc(Doc::Asset(id))) {
        let open = app.asset_docs.get(id).ok()?;
        Self::Asset {
            package: open.package.clone(),
            name: open.asset().name.clone(),
            step: crate::app::asset_docs::step_word(open.step).to_owned(),
            only: open.missing_only,
        }
    }
    open(app, key, Self::Asset { package, name, step, only }) {
        let id = app.asset_open(&package, &name)?;
        if let Some(step) = crate::app::asset_docs::step_of(&step) {
            app.asset_step(id, step)?;
        }
        app.asset_docs.get_mut(id)?.missing_only = only;
        Doc::Asset(id)
    }
    @key Self::Asset { package, name, .. } => format!("asset:{package}/{name}");

}

fn is_false(value: &bool) -> bool {
    !*value
}

fn text_mark(text: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum GameContentItem {
    Starter(String),
    PackageFile(PathBuf),
}

fn game_content_item(row: &crate::app::game_setup::game_content::Row) -> Option<GameContentItem> {
    match row.origin {
        Origin::Package => row.path.clone().map(GameContentItem::PackageFile),
        _ => Some(GameContentItem::Starter(row.id.clone())),
    }
}

fn item_identity(row: &Value) -> Option<(String, Option<String>, Option<String>)> {
    let source = row["source"].as_str().map(str::to_owned);
    let tag = row["tag"].as_str().map(str::to_owned);
    if source.is_none() && tag.is_none() {
        return None;
    }
    Some((row["kind"].as_str()?.to_owned(), source, tag))
}

fn package_selection(app: &App) -> Option<(String, Option<String>, Option<String>)> {
    let picked = app.package_document.picked_item.as_deref()?;
    let rows = app.package_document.read.as_ref()?["items"].as_array()?;
    let row = rows
        .iter()
        .find(|row| row["asset"].as_str() == Some(picked))?;
    item_identity(row)
}

fn unique<T>(values: impl IntoIterator<Item = T>) -> Option<T> {
    let mut values = values.into_iter();
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

fn open_source(
    app: &mut App,
    package: &str,
    asset: &str,
    source: Option<&str>,
) -> Result<Doc, String> {
    let data = app.data_root();
    let manifest =
        crate::app::package_doc::manifest_of(&data, package).map_err(|e| e.to_string())?;
    let at = unique(
        manifest
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                if let Some(source) = source {
                    item.source.as_deref() == Some(source)
                } else {
                    ::workspace::added_tag(item)
                        .is_some_and(|key| crate::app::assets::tag_id(&key) == asset)
                }
            })
            .map(|(at, _)| at),
    )
    .ok_or("its source is missing or ambiguous in the package")?;
    let item = &manifest.items[at];
    if item.kind == ::content::package::Kind::Sound
        && let Some(path) = item.source.as_deref()
    {
        if !::workspace::added_tag(item).is_some_and(|key| crate::app::assets::tag_id(&key) == asset) {
            return Err("the package source now names a different tag".into());
        }
        return app.mix_open_item(package, path).map(Doc::Sound);
    }
    if let Some(source) = crate::app::assets::source_asset(&data, package, at) {
        if source.asset() != asset {
            return Err("the package source now names a different tag".into());
        }
        let doc = app.hold_source_asset(source);
        app.tabs.add(Tab {
            doc,
            map: None,
            item: None,
            item_path: None,
            bench: None,
            preview: false,
        });
        return Ok(doc);
    }
    app.open_page(&format!("item:{package}:{at}"))?;
    let doc = app.front_doc().ok_or("the source did not open")?;
    app.source_asset(doc)
        .is_some_and(|held| {
            held.package == package
                && match (&held.view, source) {
                    (SourceView::VrGrip(grip), Some(path)) => grip.source_path() == path,
                    _ => held.asset() == asset,
                }
        })
        .then_some(doc)
        .ok_or_else(|| "the source did not open as an authored asset".into())
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// A snapshot of the strip, with the front identified separately from
    /// order, and any tab behind a link page identified by the same key.
    pub(crate) fn restart_documents(&self) -> Value {
        let mut records = Vec::new();
        let front = self.front_page();
        let mut front_key = None;
        let mut history = Vec::new();
        let mut identities = std::collections::BTreeMap::new();
        let mut behind = None;
        for page in self.strip_pages() {
            let Some(state) = State::capture(self, page) else {
                continue;
            };
            let same = state.key(self, page);
            let seen = identities.entry(same.clone()).or_insert(0_u32);
            *seen += 1;
            let key = if *seen > 1 {
                format!("{same}#{seen}")
            } else {
                same
            };
            let doc = match page {
                Page::World => Some(Doc::Map),
                Page::Doc(doc) => Some(doc),
                _ => None,
            };
            let tab = doc.and_then(|doc| self.tabs.open.iter().find(|tab| tab.doc == doc));
            if page == front {
                front_key = Some(key.clone());
            }
            if doc.is_some() && self.front_doc() == doc {
                behind = Some(key.clone());
            }
            if let Some(at) = doc.and_then(|doc| self.tabs.history.iter().position(|d| *d == doc)) {
                history.push((at, key.clone()));
            }
            let bench = doc
                .and_then(|doc| {
                    let for_doc = |link: &&Link| match (&link.address, doc) {
                        (Address::Tag { key, .. }, Doc::Tag(id)) => self
                            .tags
                            .tag(id)
                            .is_some_and(|t| t.group == key.group && t.name == key.path),
                        (Address::Tag { key, .. }, Doc::Map) => key.group.0 == *b"scnr",
                        _ => false,
                    };
                    let active = (self.front_doc() == Some(doc))
                        .then(|| self.frame.chain.current())
                        .flatten()
                        .filter(for_doc);
                    active.or_else(|| tab.and_then(|tab| tab.bench.as_ref()).filter(for_doc))
                })
                .map(Into::into);
            let record = Record {
                version: state.version(),
                key,
                title: self.page_title(page),
                bench,
                preview: tab.is_some_and(|tab| tab.preview),
                state,
            };
            match serde_json::to_value(&record) {
                Ok(value) => records.push(value),
                Err(_) => records.push(json!({ "key": record.key, "title": record.title })),
            }
        }
        history.sort_by_key(|(at, _)| *at);
        json!({
            "front": front_key,
            "front_title": self.page_title(front),
            "behind": behind,
            "scope": self.scope().id(),
            "history": history.into_iter().map(|(_, key)| key).collect::<Vec<_>>(),
            "records": records,
        })
    }

    /// Reopen records after the level has landed. An interaction since
    /// startup keeps the live page, history and chain in front.
    pub(crate) fn restore_documents(&mut self, data: &Value, focus: bool) -> Value {
        let Some(records) = data["records"].as_array() else {
            return Value::Null;
        };
        let chain = self.frame.chain.clone();
        let (tool, front, scope) = (self.tool, self.tabs.front, self.tabs.scopes.clone());
        let old_order = self.tabs.order.clone();
        let old_history = self.tabs.history.clone();
        let rules_show = self.rules.show;
        let old_pages = self
            .strip_pages()
            .into_iter()
            .map(|page| {
                let key = State::capture(self, page)
                    .map_or_else(|| self.page_key(page), |state| state.key(self, page));
                (key, page)
            })
            .collect::<Vec<_>>();
        let mut restored = Vec::new();
        let mut dropped = Vec::new();
        for row in records {
            let logged = self.log.mark();
            match self.restore_record(row, focus, &old_pages) {
                Ok(pair) => {
                    if !restored.iter().any(|(key, _)| *key == pair.0) {
                        restored.push(pair);
                    }
                }
                Err(why) => {
                    let key = row["key"].as_str().unwrap_or("unknown page");
                    if !self
                        .log
                        .since(logged)
                        .iter()
                        .any(|line| matches!(&line.status, editor_core::Status::Error(_)))
                    {
                        self.log_only(format!("Restart: {key} was dropped ({why})"));
                    }
                    dropped.push(json!({ "id": key, "reason": why }));
                }
            }
        }
        let page_for = |key: &Value| {
            restored
                .iter()
                .find(|(id, _)| key.as_str() == Some(id.as_str()))
                .map(|(_, page)| *page)
        };
        let doc_for = |key: &Value| match page_for(key)? {
            Page::Doc(doc) => Some(doc),
            Page::World => Some(Doc::Map),
            _ => None,
        };
        let wanted = page_for(&data["front"]);
        self.frame.chain = chain.clone();
        self.tabs.front = front;
        self.tabs.scopes = scope;
        self.tool = tool;
        if focus {
            self.tabs.order = restored.iter().map(|(_, page)| *page).collect();
            self.tabs.history = data["history"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(doc_for)
                .collect();
            if let Some(doc) = doc_for(&data["behind"]) {
                self.focus_doc(doc);
            }
            match wanted {
                Some(Page::Doc(doc)) => {
                    self.focus_tab(doc);
                    if chain.current().is_some_and(|link| {
                        frame::brought_by(link, doc)
                            || matches!(doc, Doc::Tag(_))
                                && self
                                    .tabs
                                    .open
                                    .iter()
                                    .find(|t| t.doc == doc)
                                    .and_then(|t| t.bench.as_ref())
                                    .is_some_and(|bench| bench.address == link.address)
                    }) {
                        self.frame.chain = chain;
                    }
                }
                Some(Page::Link(page)) => {
                    if chain
                        .current()
                        .is_some_and(|l| LinkPage::of(&l.address) == Some(page))
                        || self.front_page() == Page::Link(page)
                    {
                        self.frame.chain = chain;
                    } else {
                        self.open_link_page(page);
                    }
                    if page == LinkPage::Films {
                        self.restore_capture_front();
                    }
                }
                Some(Page::Tag) => {
                    self.tabs.set_front(None);
                    self.frame.chain = chain;
                }
                Some(Page::World | Page::Scripts | Page::Cinematics | Page::Sky) => {
                    if self.front_doc() != Some(Doc::Map) {
                        self.focus_doc(Doc::Map);
                    }
                    self.tool = tool;
                    self.frame.chain = chain;
                }
                None => {
                    // An unavailable page's old link cannot select an
                    // unrelated object in the document that remains.
                    self.frame.chain.restore(None);
                }
            }
            if let Some(scope) = super::Scope::ALL
                .into_iter()
                .find(|scope| data["scope"].as_str() == Some(scope.id()))
            {
                self.tabs.scopes.shown = scope;
                self.tabs.scopes.seen = (self.tool, self.tabs.front);
            }
        } else {
            self.rules.show = rules_show;
            self.tabs.order = old_order;
            self.tabs.history = old_history;
        }
        self.frame.front_seen = self.front_doc();
        let front = self.front_page();
        json!({
            "restored": restored.iter().map(|(key, _)| key).collect::<Vec<_>>(),
            "dropped": dropped,
            "front": restored.iter().find(|(_, page)| *page == front).map(|(key, _)| key),
            "focus": focus,
        })
    }

    fn restore_capture_front(&mut self) {
        let Some(link) = self.frame.chain.current().cloned() else {
            return;
        };
        let Address::Other { kind, rest } = &link.address else {
            return;
        };
        let path = Path::new(rest);
        let chain = self.frame.chain.clone();
        match kind.as_str() {
            crate::app::films::SHOT => self.open_shot(path),
            crate::app::films::FILM => self.show_film(path),
            _ => self.open_films(),
        }
        self.frame.chain = chain;
    }

    fn restore_record(
        &mut self,
        value: &Value,
        focus: bool,
        old_pages: &[(String, Page)],
    ) -> Result<(String, Page), String> {
        let record: Record = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        if record.version != record.state.version() {
            return Err(format!("unknown page version {}", record.version));
        }
        if !focus
            && let Some(page) = old_pages
                .iter()
                .find(|(key, _)| *key == record.key)
                .map(|(_, page)| *page)
        {
            return Ok((record.key, page));
        }
        // Never replace a document edited while another record was loading.
        if !focus && self.tabs.open.iter().any(|tab| self.doc_dirty(tab.doc)) {
            return Err("another document has unsaved edits".into());
        }
        let page = record.state.reopen(self, &record.key)?;
        let doc = match page {
            Page::Doc(doc) => doc,
            Page::World => Doc::Map,
            _ => return Ok((record.key, page)),
        };
        let bench = record.bench.and_then(|saved| match saved.link(self) {
            Ok(link) => Some(link),
            Err(why) => {
                self.log_only(format!(
                    "Restart: {}'s bench was dropped ({why})",
                    record.key
                ));
                None
            }
        });
        if let Some(tab) = self.tabs.open.iter_mut().find(|tab| tab.doc == doc) {
            tab.bench = bench;
            tab.preview = record.preview;
        }
        Ok((record.key, page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::shell_tests::{Temp, app, kit_id};
    use crate::app::tag_tests::weap_id;

    #[test]
    fn each_page_and_document_kind_has_a_round_trip_record() {
        let home = SavedLink {
            address: "home:Home".into(),
            lens: "primary".into(),
            selection: None,
            map: None,
        };
        let tag = SavedLink {
            address: "tag:weap:museum/artefact".into(),
            lens: "data".into(),
            selection: None,
            map: Some("example".into()),
        };
        let source = Some(("workshop".into(), "data/example.toml".into()));
        let records = [
            State::World {
                map: "example".into(),
            },
            State::LevelPage,
            State::LinkPage { link: home },
            State::LibraryTag { link: tag },
            State::Tag {
                map: "example".into(),
                asset: "weap:museum/artefact".into(),
                fields: true,
            },
            State::Playlists {
                path: Some("playlist.dat".into()),
                opened: true,
                default: None,
                selected: Some("Fixture".into()),
            },
            State::Ui {
                pick: Some(Screen::Native {
                    screen: "screen".into(),
                    state: "default".into(),
                }),
                selected: Some("close-button".into()),
            },
            State::Hud {
                source: Some(HudSource::Map("example".into())),
                tag: Some("hud".into()),
                widget: Some("clock".into()),
            },
            State::Rules {
                path: Some("example.rules".into()),
                starter: None,
                lens: "presets".into(),
                cursor: 9,
                text_mark: text_mark("example script"),
                preset: Some("example".into()),
            },
            State::Voice {
                id: "announcer".into(),
                setup: false,
                view: "made".into(),
                find: "word".into(),
                all: true,
                selected: Some(VoiceRow::Made(23)),
            },
            State::Forge {
                store: Some(("example".into(), "variant".into())),
                package: None,
                path: None,
                selected: Some("added:42".into()),
                selection: vec!["added:41".into(), "added:42".into()],
            },
            State::Skulls {
                source: source.clone(),
                selected: Some("blind".into()),
            },
            State::Campaigns {
                source,
                selected: Some("example".into()),
            },
            State::GameContent {
                query: "search".into(),
                origin: Some("built-in".into()),
                selected: Some(GameContentItem::Starter("type:example".into())),
            },
            State::Package {
                id: "workshop".into(),
                selected: Some(("hud".into(), Some("hud/example".into()), None)),
            },
            State::SourceAsset {
                package: "workshop".into(),
                asset: "tag:weap:museum/artefact".into(),
                source: None,
            },
            State::Material {
                path: Some("example.h2shader".into()),
                graph: None,
            },
            State::Sound {
                path: Some("example.mix.yaml".into()),
                input: None,
                empty: false,
                head: 12,
                repeat: true,
                picked: vec![93],
                lane: Some(4),
            },
        ];
        for (at, state) in records.into_iter().enumerate() {
            let record = Record {
                version: state.version(),
                key: format!("example {at}"),
                title: "Example".into(),
                bench: None,
                preview: false,
                state,
            };
            let encoded = serde_json::to_string(&record).unwrap();
            assert_eq!(serde_json::from_str::<Record>(&encoded).unwrap(), record);
        }
    }

    #[test]
    fn restores_strip_order_and_tag_lens_after_reopening_the_level() {
        let dir = Temp::new("restart-documents");
        let mut original = app(&dir.0);
        let tag = Doc::Tag(weap_id());
        original.dispatch(Action::OpenDoc(tag));
        original.dispatch(Action::FocusDoc(tag));
        let at = original.frame.chain.cursor.unwrap();
        original.frame.chain.links[at].lens = "bytes".into();
        original.dispatch(Action::OpenDoc(Doc::Tag(kit_id())));
        original.open_page("history").unwrap();
        original.move_tab(Page::Link(LinkPage::History), 2);
        original.dispatch(Action::FocusDoc(tag));
        assert_eq!(original.frame.chain.current().unwrap().lens, "bytes", "before the restart");
        let saved = original.restart_documents();
        let wanted = original.strip_pages();

        let mut next = app(&dir.0);
        let report = next.restore_documents(&saved, true);
        assert!(report["dropped"].as_array().unwrap().is_empty(), "{report}");
        assert_eq!(next.strip_pages(), wanted);
        assert_eq!(next.front_doc(), Some(tag));
        assert_eq!(next.frame.chain.current().unwrap().lens, "bytes");
    }

    #[test]
    fn bad_records_leave_other_pages_intact_and_background_restore_keeps_focus() {
        let mut original = App::new();
        original.open_page("history").unwrap();
        original.open_page("campaigns").unwrap();
        let mut saved = original.restart_documents();
        saved["records"].as_array_mut().unwrap().push(json!({
            "version": 2,
            "key": "unsupported",
            "title": "Unsupported",
            "state": { "kind": "level_page" }
        }));
        let mut next = App::new();
        next.open_page("settings").unwrap();
        let report = next.restore_documents(&saved, false);
        assert_eq!(report["dropped"].as_array().unwrap().len(), 1);
        assert_eq!(report["dropped"][0]["id"], "unsupported");
        assert_eq!(next.front_page(), Page::Link(LinkPage::Settings));
        assert!(next.strip_pages().contains(&Page::Link(LinkPage::History)));
        assert!(next.strip_pages().contains(&Page::Doc(Doc::Campaigns)));
    }
}
