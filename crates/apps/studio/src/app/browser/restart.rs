//! Reopen the browser's pages through the same routes as the tab strip.
//! Window-independent data is available before the disc and scenario.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{App, Doc, LinkPage, Page, page_off};
use crate::app::frame::{self, Link, Scope};
use crate::app::game_setup::{MapMode, game_content, game_type::Lens, skulls};
use crate::app::graph::Address;
use crate::app::level_tab::LevelTab;
use crate::app::past::{Kind, Way, Who};
use crate::app::world_tool::WorldTool;
use crate::restart_record::{CameraRecord, PlacementKey};
use crate::web::restart::{PAGE_VERSION, PageRecord, Workspace};
use scenario_edit::geometry::Camera;

#[derive(Serialize, Deserialize)]
struct World {
    camera: CameraRecord,
    lens: f32,
    speed: f32,
    tool: String,
    tab: Option<String>,
    filter: String,
    placements: Vec<(String, PlacementKey)>,
}

impl World {
    fn capture(app: &App, camera: &Camera) -> Option<Self> {
        let scenario = app.session.scenario()?;
        let placements = app
            .session
            .selection()
            .into_iter()
            .filter_map(|(kind, index)| {
                Some((
                    kind.name().to_owned(),
                    PlacementKey::capture(scenario.block(kind), index)?,
                ))
            })
            .collect();
        Some(Self {
            camera: CameraRecord::from_camera(camera),
            lens: app.camera_fov(),
            speed: app.fly_speed(),
            tool: app.world_tool().id().into(),
            tab: app.level_tab().map(|tab| tab.id().into()),
            filter: app.filter.clone(),
            placements,
        })
    }

    fn apply(self, app: &mut App) -> Result<(), String> {
        let scenario = app
            .session
            .scenario()
            .ok_or("its scenario is unavailable")?;
        let placements: Vec<_> = self
            .placements
            .iter()
            .filter_map(|(kind, key)| {
                let kind = scenario_edit::BlockKind::from_name(kind)?;
                Some((kind, key.resolve(scenario.block(kind))?))
            })
            .collect();
        if placements.len() != self.placements.len() {
            app.error("Workspace: some World selections are unavailable");
        }
        // Losing the primary should not silently promote a different object.
        let primary_ok = self.placements.first().is_none_or(|(kind, key)| {
            scenario_edit::BlockKind::from_name(kind)
                .and_then(|kind| key.resolve(app.session.scenario()?.block(kind)))
                .is_some()
        });
        if primary_ok {
            app.session.select_many(placements);
        }
        app.set_fly_speed(self.speed);
        app.set_camera_fov(self.lens);
        if let Some(camera) = self.camera.camera() {
            *app.session.camera_mut() = camera;
            app.frame.level_framed = true;
            app.frame.level_fit = None;
        } else {
            app.error("Workspace: the World camera no longer fits");
        }
        app.filter = self.filter;
        let tool = WorldTool::from_id(&self.tool).ok_or("unknown World tool")?;
        app.take_world_tool(tool)?;
        let tab = self.tab.as_deref().and_then(LevelTab::parse);
        app.game_setup.shown = MapMode::ALL
            .into_iter()
            .find(|mode| Some(mode.tab()) == tab);
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct SavedLink {
    address: String,
    lens: String,
    map: Option<String>,
}

impl From<&Link> for SavedLink {
    fn from(link: &Link) -> Self {
        Self {
            address: link.address.to_string(),
            lens: link.lens.clone(),
            map: match &link.scope {
                Scope::Everywhere => None,
                Scope::Level(map) => Some(map.clone()),
            },
        }
    }
}

impl SavedLink {
    fn resolve(self, app: &App) -> Result<Link, String> {
        if self
            .map
            .as_deref()
            .is_some_and(|map| app.loaded_map() != Some(map))
        {
            return Err("its level is unavailable".into());
        }
        let address = Address::parse(&self.address)?;
        if !frame::lens_ok(&address, &self.lens) {
            return Err(format!("the {} lens is unavailable", self.lens));
        }
        Ok(Link {
            address,
            lens: self.lens,
            selection: None,
            scope: self.map.map_or(Scope::Everywhere, Scope::Level),
        })
    }
}

fn unique<T>(values: impl IntoIterator<Item = T>) -> Option<T> {
    let mut values = values.into_iter();
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

impl App {
    pub(crate) fn workspace(&self, camera: &Camera) -> Workspace {
        let pages: Vec<_> = self
            .strip_pages()
            .into_iter()
            .map(|page| self.page_record(page, camera))
            .collect();
        let front = self.page_key(self.front_page());
        let behind = self.front_doc().map(|doc| self.page_key(Page::Doc(doc)));
        Workspace {
            pages,
            front,
            behind,
            layout: json!({
                "panel": self.frame.panel.snapshot(),
                "panes": self.frame.panes.snapshot(),
                "widths": self.frame.widths.snapshot(),
                "library": self.frame.library.snapshot(),
                "library_open": self.frame.library.asked,
                "drawer": self.frame.drawer.map(frame::Drawer::id),
                "folded": self.frame.aside_folded,
                "tags_home": {
                    "maps": self.frame.tags_home.maps,
                    "shared": self.frame.tags_home.shared,
                    "by_thing": self.frame.tags_home.by_thing,
                    "by_type": self.frame.tags_home.by_type,
                    "search_tree": self.frame.tags_home.search_tree,
                },
            }),
            strings: self.string_drafts.restart_record(),
            ui: Value::Null,
        }
    }

    /// The small state each existing page route needs to reopen its data.
    fn page_record(&self, page: Page, camera: &Camera) -> PageRecord {
        let key = self.page_key(page);
        let view = match page {
            Page::World => serde_json::to_value(World::capture(self, camera)).unwrap_or_default(),
            Page::Link(LinkPage::History) => {
                let page = &self.past.page;
                let way = match page.way { Way::Line => "line", Way::Beside => "beside", Way::Blink => "blink" };
                json!({
                    "key": page.picked,
                    "then": page.then,
                    "way": way,
                    "no_ghosts": page.no_ghosts,
                    "find": page.filter.find,
                    "what": page.filter.what.map(Kind::words),
                    "who": page.filter.who.map(Who::words),
                    "package": page.filter.package,
                })
            }
            Page::Link(LinkPage::Guide) => json!({"page": self.guide_page()}),
            Page::Cinematics => json!({"name": self.cinematics.selected, "playhead": self.cinematics.playhead}),
            Page::Sky => json!({
                "look": self.sky_screen.look, "across": self.sky_screen.across,
                "orbit": self.sky_screen.orbit, "far": self.sky_screen.far,
            }),
            Page::Doc(doc @ Doc::Tag(_)) => {
                let here = self.frame.chain.current().filter(|link| link.address.to_string() == key);
                let link = (self.front_doc() == Some(doc)).then_some(here).flatten().or_else(|| self.tab_bench(doc));
                let preview = self.tabs.open.iter().any(|tab| tab.doc == doc && tab.preview);
                json!({"bench": link.map(SavedLink::from), "preview": preview})
            }
            Page::Doc(Doc::Rules) => json!({
                "title": self.rules.title,
                "path": self.rules.path,
                "text": self.rules.saved_text(),
                "cursor": self.rules.cursor,
                "lens": self.game_setup.game_type.lens.word(),
            }),
            Page::Doc(Doc::Material(id)) => self.shader_graphs.get(id).ok().map_or(Value::Null, |graph| json!({
                "title": graph.title(),
                "path": graph.path,
                "graph": (!graph.is_changed()).then(|| graph.text().ok()).flatten(),
            })),
            Page::Doc(Doc::Sound(id)) => self.mixes.get(id).ok().map_or(Value::Null, |mix| json!({
                "path": mix.path, "head": mix.head, "repeat": mix.repeat, "picked": mix.picked, "lane": mix.lane,
            })),
            Page::Doc(Doc::Playlists) => self.restart_playlists(),
            Page::Doc(Doc::Skulls) => {
                let page = &self.game_setup.skulls;
                json!({
                    "source": page.source.as_ref().map(|source| (&source.package, &source.path)),
                    "selected": skulls::cards(&page.set).into_iter().find(|card| card.index == page.selected).map(|card| card.key),
                })
            }
            Page::Doc(Doc::Campaigns) => {
                let page = &self.game_setup.campaign;
                json!({"source": page.source, "selected": page.selected.and_then(|at| page.missions.get(at)).map(|mission| &mission.map)})
            }
            Page::Doc(Doc::GameContent) => {
                let selected = self.game_setup.content_selected.as_deref();
                let path = self.game_setup.rows.as_deref().into_iter().flatten()
                    .find(|row| Some(row.id.as_str()) == selected).and_then(|row| row.path.as_deref());
                json!({
                    "find": self.game_setup.content_query,
                    "origin": self.game_setup.content_origin.map(|origin| origin.word()),
                    "selected": selected.filter(|id| !id.starts_with("item:")),
                    "source": path,
                })
            }
            Page::Doc(Doc::Package) => {
                let selected = self.package_document.picked_item.as_deref().and_then(|picked| {
                    let rows = self.package_document.read.as_ref()?["items"].as_array()?;
                    item_identity(rows.iter().find(|row| row["asset"].as_str() == Some(picked))?)
                });
                json!({"selected": selected})
            }
            Page::Doc(doc @ Doc::SourceAsset(_)) => self.source_asset(doc).map_or(Value::Null, |item| json!({
                "package": item.package,
                "asset": item.asset(),
                "source": match &item.view {
                    crate::app::source_asset::SourceView::Picture(file) => Some(file),
                    _ => None,
                },
            })),
            _ => Value::Null,
        };
        PageRecord {
            key,
            version: PAGE_VERSION,
            view,
        }
    }

    pub(crate) fn prepare_workspace(&mut self, workspace: &Workspace) {
        let layout = &workspace.layout;
        self.frame.panel = frame::PanelLayout::restore(&layout["panel"]);
        self.frame.panes = crate::app::panes::Panes::restore(&layout["panes"]);
        self.frame.widths = frame::Widths::restore(&layout["widths"]);
        self.frame.library = frame::LibraryState::restore(&layout["library"]);
        self.frame.library.asked = layout["library_open"] == true;
        self.frame.drawer = layout["drawer"].as_str().and_then(frame::Drawer::parse);
        self.frame.aside_folded = layout["folded"] == true;
        let tags = &layout["tags_home"];
        self.frame.tags_home = frame::TagsHome {
            maps: tags["maps"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            shared: tags["shared"] == true,
            by_thing: tags["by_thing"] == true,
            by_type: tags["by_type"] == true,
            search_tree: tags["search_tree"] == true,
        };
        if let Some(page) =
            LinkPage::from_key(&workspace.front).filter(|page| page_off(*page).is_none())
        {
            self.open_tool_page(page);
        }
    }

    pub(crate) fn restore_workspace(&mut self, workspace: &Workspace, focus: bool) {
        if let Some(record) = workspace.strings.as_ref() {
            if let Err(why) = self.string_drafts.restore_record(record) {
                self.error(format!("Workspace: string drafts were not restored: {why}"));
            }
        }
        if !focus {
            return;
        }

        let mut pages = Vec::new();
        for record in &workspace.pages {
            if record.key == "home" {
                continue;
            }
            match self.restore_page(record) {
                Ok(page) if !pages.iter().any(|(_, existing)| *existing == page) => {
                    pages.push((record.key.as_str(), page));
                }
                Ok(_) => self.error(format!("Workspace: duplicate page {}", record.key)),
                Err(why) => self.error(format!("Workspace: {} was dropped: {why}", record.key)),
            }
        }
        // The helper opens pages through normal routes. Focus and order are
        // assigned once after all available pages have opened.
        self.tabs.order = pages.iter().map(|(_, page)| *page).collect();
        let find = |key: &str| {
            pages
                .iter()
                .find(|(saved, _)| *saved == key)
                .map(|(_, page)| *page)
        };
        if let Some(page) = workspace.behind.as_deref().and_then(find) {
            self.restore_front(page);
        }
        self.restore_front(find(&workspace.front).unwrap_or(Page::Link(LinkPage::Home)));
    }

    fn restore_front(&mut self, page: Page) {
        if let Page::Doc(doc @ Doc::Tag(_)) = page {
            let saved = self.tab_bench(doc).cloned();
            self.focus_doc(doc);
            if let Some(saved) = saved {
                self.frame.chain.open(saved);
            }
        } else if let Page::Doc(doc) = page {
            self.focus_doc(doc);
        } else {
            let key = self.page_key(page);
            let _ = self.open_page(&key);
        }
    }

    fn restore_page(&mut self, record: &PageRecord) -> Result<Page, String> {
        if record.version != PAGE_VERSION {
            return Err("unknown page record version".into());
        }
        let key = record.key.as_str();
        let view = &record.view;
        let text = |field: &str| view[field].as_str();
        let versioned_source = || {
            serde_json::from_value::<Option<(String, String)>>(view["source"].clone())
                .unwrap_or_default()
        };
        match key {
            "world" => {
                self.open_world()?;
                if !view.is_null() {
                    let world: World =
                        serde_json::from_value(view.clone()).map_err(|why| why.to_string())?;
                    world.apply(self)?;
                }
            }
            "history" => {
                self.open_tool_page(LinkPage::History);
                self.restore_history(view);
            }
            "guide" => {
                self.open_tool_page(LinkPage::Guide);
                if let Some(page) = text("page") {
                    self.open_guide(page)?;
                }
            }
            "cinematics" => {
                self.open_page(key)?;
                if let Some(name) = text("name") {
                    self.dispatch(crate::app::Action::Cinematic(
                        crate::app::CinematicAction::Select(name.into()),
                    ));
                    self.cinematics.playhead = view["playhead"]
                        .as_u64()
                        .and_then(|at| u32::try_from(at).ok())
                        .unwrap_or_default();
                }
            }
            "sky" => {
                self.open_page(key)?;
                if let (Ok(look), Some(across)) = (
                    serde_json::from_value(view["look"].clone()),
                    view["across"].as_f64(),
                ) {
                    self.sky_screen.look_to(look, across as f32);
                }
                if let (Ok(orbit), Some(far)) = (
                    serde_json::from_value(view["orbit"].clone()),
                    view["far"].as_f64(),
                ) {
                    self.sky_screen.orbit_to(orbit, far as f32);
                }
            }
            "rules" => {
                if let Some(path) = text("path")
                    .map(Path::new)
                    .filter(|path| path.starts_with(self.data_root()))
                {
                    self.rules.open_path(path)?;
                } else if let Some(saved) = text("text").filter(|text| !text.is_empty()) {
                    self.open_script(text("title").unwrap_or("Untitled.rules"), saved.as_bytes());
                }
                self.open_doc(Doc::Rules);
                self.game_setup.game_type.lens = Lens::ALL
                    .into_iter()
                    .find(|lens| Some(lens.word()) == text("lens"))
                    .unwrap_or_default();
                self.rules.cursor = text_boundary(&self.rules.text, view["cursor"].as_u64());
                // Do not request keyboard focus while another page is being reopened.
                self.rules.want_cursor = None;
                self.rules.show = false;
            }
            "playlists" => self.restore_playlists(view)?,
            "skulls" => {
                if let Some((package, path)) = versioned_source() {
                    self.skulls_open(&package, &path)
                        .map_err(|why| why.to_string())?;
                }
                self.open_doc(Doc::Skulls);
                if let Some(key) = text("selected")
                    && let Some(card) = skulls::cards(&self.game_setup.skulls.set)
                        .into_iter()
                        .find(|card| card.key == key)
                {
                    self.game_setup.skulls.selected = card.index;
                }
            }
            "campaigns" => {
                if let Some((package, path)) = versioned_source() {
                    self.campaign_open(&package, &path)
                        .map_err(|why| why.to_string())?;
                }
                self.open_doc(Doc::Campaigns);
                self.game_setup.campaign.selected = text("selected").and_then(|map| {
                    unique(
                        self.game_setup
                            .campaign
                            .missions
                            .iter()
                            .enumerate()
                            .filter(|(_, mission)| mission.map == map)
                            .map(|(at, _)| at),
                    )
                });
            }
            game_content::KIND => {
                self.open_doc(Doc::GameContent);
                self.game_setup.content_query = text("find").unwrap_or_default().into();
                self.game_setup.content_origin = text("origin").and_then(game_content::Origin::of);
                let source = text("source").map(Path::new);
                let selected = text("selected");
                if source.is_some() || selected.is_some() {
                    self.game_setup.content_selected = unique(
                        self.game_content_cached()
                            .iter()
                            .filter(|row| {
                                source.map_or_else(
                                    || Some(row.id.as_str()) == selected,
                                    |path| row.path.as_deref() == Some(path),
                                )
                            })
                            .map(|row| row.id.clone()),
                    );
                    if self.game_setup.content_selected.is_none() {
                        self.error("Workspace: the selected game type is unavailable");
                    }
                }
            }
            key if key.starts_with("material:") => {
                let graph = text("graph").ok_or("open or save the material first")?;
                let name = text("path").or_else(|| text("title")).unwrap_or("Material");
                let id = self.shader_graphs.open_text(name, graph)?;
                self.open_doc(Doc::Material(id));
            }
            key if key.starts_with("mix:") => {
                let path = text("path")
                    .map(Path::new)
                    .filter(|path| path.starts_with(self.data_root()))
                    .ok_or("the sound has no saved project")?;
                let id = self.mix_open(path)?;
                let mix = self.mixes.get_mut(id)?;
                mix.head = view["head"]
                    .as_u64()
                    .unwrap_or_default()
                    .min(mix.end());
                mix.repeat = view["repeat"] == true;
                mix.picked = view["picked"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_u64)
                    .filter(|id| {
                        mix.project()
                            .tracks
                            .iter()
                            .any(|track| track.clips.iter().any(|clip| clip.id == *id))
                    })
                    .collect();
                mix.lane = view["lane"]
                    .as_u64()
                    .filter(|id| mix.project().tracks.iter().any(|track| track.id == *id));
            }
            key if key.starts_with("tag:") => {
                let address = Address::parse(key)?;
                let Address::Tag { key: tag, .. } = address else {
                    return Err("not a tag address".into());
                };
                let id = unique(
                    self.tags
                        .tags()
                        .iter()
                        .filter(|entry| {
                            entry.group == tag.group && entry.name.eq_ignore_ascii_case(&tag.path)
                        })
                        .map(|entry| entry.id),
                )
                .ok_or("the tag is unavailable or ambiguous")?;
                let doc = Doc::Tag(id);
                self.open_doc(doc);
                if let Some(tab) = self.tabs.open.iter_mut().find(|tab| tab.doc == doc) {
                    tab.preview = view["preview"] == true;
                }
                if let Some(record) = view.get("bench").filter(|record| !record.is_null()) {
                    match serde_json::from_value::<SavedLink>(record.clone())
                        .map_err(|why| why.to_string())
                        .and_then(|link| link.resolve(self))
                    {
                        Ok(link) if link.address.to_string() == key => {
                            if let Some(tab) = self.tabs.open.iter_mut().find(|tab| tab.doc == doc)
                            {
                                tab.link = Some(link.clone());
                            }
                            self.frame.chain.open(link);
                        }
                        _ => self.error(format!("Workspace: {key} has a different lens")),
                    }
                }
            }
            key if key.starts_with("item:") => {
                let package = text("package").ok_or("its package is unavailable")?;
                let asset = text("asset").ok_or("its source is unavailable")?;
                let manifest = crate::app::package_doc::manifest_of(&self.data_root(), package)
                    .map_err(|why| why.to_string())?;
                let at = unique(
                    manifest
                        .items
                        .iter()
                        .enumerate()
                        .filter(|(_, item)| {
                            ::workspace::added_tag(item)
                                .is_some_and(|tag| crate::app::source_asset::tag_id(&tag) == asset)
                                && text("source")
                                    .is_none_or(|source| item.source.as_deref() == Some(source))
                        })
                        .map(|(at, _)| at),
                )
                .ok_or("its source is missing or ambiguous in its package")?;
                self.open_page(&format!("item:{package}:{at}"))?;
            }
            key if key.starts_with("package:") => {
                let id = key.trim_start_matches("package:");
                if self.package_as_read(id).is_none() {
                    return Err("the package is unavailable".into());
                }
                self.open_page(key)?;
                if let Some(selected) = item_identity(&view["selected"]) {
                    let read = self
                        .package_document
                        .read
                        .as_ref()
                        .and_then(|read| read["items"].as_array());
                    self.package_document.picked_item = unique(
                        read.into_iter()
                            .flatten()
                            .filter(|row| item_identity(row).as_ref() == Some(&selected))
                            .filter_map(|row| row["asset"].as_str()),
                    )
                    .map(str::to_owned);
                    if self.package_document.picked_item.is_none() {
                        self.error(format!(
                            "Workspace: the selected item in {id} is unavailable"
                        ));
                    }
                }
            }
            _ => self.open_page(key)?,
        }
        Ok(self.front_page())
    }

    fn restore_history(&mut self, value: &Value) {
        self.past_follow();
        let known = |key: &str| {
            self.past
                .book
                .as_ref()
                .is_some_and(|book| book.entry(key).is_some())
        };
        let picked = value["key"]
            .as_str()
            .filter(|key| known(key))
            .map(str::to_owned);
        let then = value["then"]
            .as_str()
            .filter(|key| known(key))
            .map(str::to_owned);
        if (value["key"].is_string() && picked.is_none())
            || (value["then"].is_string() && then.is_none())
        {
            self.error("Workspace: the History entry is unavailable");
        }
        let page = &mut self.past.page;
        page.picked = picked;
        page.thing = 0;
        page.then = then;
        page.filter.find = value["find"].as_str().unwrap_or_default().into();
        page.filter.what = Kind::ALL
            .into_iter()
            .find(|kind| value["what"].as_str() == Some(kind.words()));
        page.filter.who = Who::ALL
            .into_iter()
            .find(|who| value["who"].as_str() == Some(who.words()));
        page.filter.package = value["package"].as_str().map(str::to_owned);
        page.way = match value["way"].as_str() {
            Some("beside") => Way::Beside,
            Some("blink") => Way::Blink,
            _ => Way::Line,
        };
        page.no_ghosts = value["no_ghosts"] == true;
    }
}

fn item_identity(row: &Value) -> Option<(String, Option<String>, Option<String>)> {
    let (kind, source, tag) = if let Some(parts) = row.as_array() {
        (
            parts.first()?.as_str()?,
            parts.get(1)?.as_str(),
            parts.get(2)?.as_str(),
        )
    } else {
        (
            row["kind"].as_str()?,
            row["source"].as_str(),
            row["tag"].as_str(),
        )
    };
    (source.is_some() || tag.is_some()).then(|| {
        (
            kind.to_owned(),
            source.map(str::to_owned),
            tag.map(str::to_owned),
        )
    })
}

fn text_boundary(text: &str, position: Option<u64>) -> usize {
    let mut pos = position
        .and_then(|position| usize::try_from(position).ok())
        .unwrap_or_default()
        .min(text.len());
    while !text.is_char_boundary(pos) {
        pos -= 1;
    }
    pos
}
