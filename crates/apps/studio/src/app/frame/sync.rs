//! The chain and the app kept in step (docs/apps/studio/frame.md, "The
//! frame"): a level newly open starts the chain at its scenario, with the
//! camera over the whole map ("Opening a level"); a placement picked in
//! Here is a hop to it from the scenario; a link reached on the chain
//! brings the app to it (a tag shown in the field panel, a placement
//! selected in the level). A document with no address (a variant, a
//! playlist, a screen) brings the chain back to Here, so the Bench shows it.
use scenario_edit::BlockKind;
use scenario_edit::layout::BLOCKS;
use tags::defs::fourcc_text;
use ::tags::repo::TagKey;

use super::{Link, Scope};
use crate::app::graph::Address;
use crate::app::{App, Doc, NavAction, places, tag_api};

/// The address of a placement of the open level.
pub fn place_address(map: &str, kind: BlockKind, index: usize) -> Option<Address> {
    let def = BLOCKS.iter().find(|d| d.kind == kind && d.object_type.is_some())?;
    Some(Address::Other {
        kind: "place".into(),
        rest: format!("{map}/{}/{index}", places::slug(def.label)),
    })
}

/// A document the chain has no address for: the Bench shows it at Here.
pub fn off_chain(doc: Doc) -> bool {
    !matches!(doc, Doc::Map | Doc::Tag(_))
}

/// The tool document `doc` is the one the bench of `link` opened: the HUD
/// tool's for a HUD (`nhdt`, `hudg`, `hud:`), UI Screens' for a screen
/// (`wgit`, `screen:`, ...). It coming to the front keeps the chain.
pub fn brought_by(link: &Link, doc: Doc) -> bool {
    let t = super::NodeType::of(&link.address);
    (doc == Doc::Hud && t == super::NodeType::HUD) || (doc == Doc::Ui && t == super::NodeType::SCREEN)
}

impl App {
    /// The open level's scenario tag.
    pub fn scenario_key(&mut self) -> Option<TagKey> {
        if !self.session.is_open() {
            return None;
        }
        self.sync_tags();
        let t = self.tags.tags().iter().find(|t| t.group.0 == *b"scnr")?;
        Some(TagKey::new(t.group, &t.name))
    }

    /// The chain's link of the open level's scenario: where a pick in
    /// Here hops from, and where clearing it comes back to.
    pub fn scenario_link(&self) -> Option<usize> {
        self.frame
            .chain
            .links
            .iter()
            .position(|l| matches!(&l.address, Address::Tag { key, .. } if key.group.0 == *b"scnr"))
    }

    pub(in crate::app) fn opening_aspect(&self) -> f32 {
        self.frame.picture_aspect.unwrap_or(1.4).clamp(0.4, 4.0)
    }

    /// Keep the camera computed by the map loader. The first frame only
    /// needs a new fit if the pane changed shape during the read.
    pub(in crate::app) fn accept_opening_camera(&mut self, fitted_aspect: Option<f32>) {
        self.see_level();
        let has_world = !self.session.world().0.is_empty();
        self.frame.level_framed =
            fitted_aspect.is_none() || has_world || !self.session.markers().is_empty();
        self.frame.level_fit = fitted_aspect
            .filter(|_| self.frame.level_framed)
            .map(|aspect| (*self.session.camera(), aspect, has_world));
    }

    /// Frame the play space once it has content and refit an automatic
    /// view on resize until the camera is moved.
    fn fit_level_camera(&mut self) {
        let fresh = !self.frame.level_framed;
        let has_world = !self.session.world().0.is_empty();
        let has_markers = !self.session.markers().is_empty();
        if !has_world && !has_markers {
            return;
        }
        let aspect = self.opening_aspect();
        if !fresh {
            let Some((cam, was_aspect, had_world)) = self.frame.level_fit else {
                return;
            };
            let moved = *self.session.camera() != cam;
            let changed = (has_world && !had_world) || (aspect - was_aspect).abs() > 0.02;
            if moved || !changed {
                return;
            }
        }
        self.frame.level_framed = true;
        self.session.frame_play(aspect);
        self.frame.level_fit = Some((*self.session.camera(), aspect, has_world));
    }

    /// Put the camera over the level now (`Frame all`): the play space
    /// from yaw 45 degrees and 35 degrees down, fitted to the picture, and
    /// remember it so a later fit knows the user has not moved it.
    pub fn frame_level_camera(&mut self) {
        let aspect = self.opening_aspect();
        let world = self.session.world().0;
        let has_world = !world.is_empty();
        if has_world {
            let bounds = self.session.play_bounds();
            *self.session.camera_mut() = crate::camera::fit_bounds(&bounds, aspect, 0.92);
        } else {
            self.session.frame_all();
        }
        self.frame.level_fit = Some((*self.session.camera(), aspect, has_world));
    }

    /// The open level, after forgetting the last level's lens, peek and
    /// framing the first time it is seen.
    fn see_level(&mut self) -> Option<String> {
        let level = self.loaded_map().map(str::to_owned);
        if level != self.frame.level_seen {
            self.frame.peek = None;
            self.frame.level_seen = level.clone();
            self.frame.level_started = None;
            self.frame.level_framed = false;
            self.frame.level_fit = None;
        }
        level
    }

    /// A caller put the camera where it wants it (`view.camera`): the
    /// open level counts as framed, so neither its opening camera nor a
    /// later fit moves the camera, even when no frame has drawn since the
    /// level opened (`h2-editor --serve`, whose first frame is a
    /// capture's).
    pub(crate) fn keep_level_camera(&mut self) {
        if self.see_level().is_some() {
            self.frame.level_framed = true;
            self.frame.level_fit = None;
        }
    }

    /// A level newly open: the chain starts at its scenario and the World
    /// shows the level's opening camera.
    fn open_level(&mut self) {
        // The World frames the level the moment it is open, whether or not
        // its scenario is known yet (`Session::frame_play`: the box its
        // spawns, flags and netgame equipment mark, else the trimmed
        // structure's bounds, seen from open air).
        let level = self.see_level();
        // Framed on the first frame the level has anything to frame: the
        // placements load after the level is open, and framing on an empty
        // level leaves the camera at its default, far off. It fits again
        // when the structure arrives or the picture changes shape, until
        // the camera is moved by hand.
        if level.is_some() {
            self.fit_level_camera();
        }
        if level == self.frame.level_started {
            return;
        }
        let (Some(map), Some(key)) = (level, self.scenario_key()) else {
            return;
        };
        self.frame.level_started = Some(map.clone());
        self.frame.chain.restore(None);
        self.frame.chain.hop(Link {
            address: Address::tag(&key),
            lens: "primary".into(),
            selection: None,
            scope: Scope::Level(map),
        });
    }

    /// Bring the bench to the selected document. A chain link remembers its
    /// lens and selection even when the document was visited via another tab.
    pub(crate) fn focus_document_bench(&mut self, doc: Doc) {
        if matches!(doc, Doc::Tag(_) | Doc::Map) {
            self.open_level();
        }
        let key = match doc {
            Doc::Map => self.scenario_key(),
            Doc::Tag(id) => self.tags.tag(id).map(|t| TagKey::new(t.group, &t.name)),
            _ => None,
        };
        let Some(key) = key else {
            self.frame.chain.restore(None);
            return;
        };
        let map_name = self.loaded_map();
        let same_tag = |link: &Link| {
            matches!(&link.address, Address::Tag { key: held, map, part: None }
                if *held == key && map.as_deref().is_none_or(|m| Some(m) == map_name))
                && match &link.scope {
                    Scope::Level(level) => Some(level.as_str()) == map_name,
                    Scope::Everywhere => true,
                }
        };
        if let Some(i) = self.frame.chain.links.iter().rposition(same_tag) {
            self.frame.chain.restore(Some(i));
        } else if let Some(link) = self.tab_bench(doc).filter(|link| same_tag(link)).cloned() {
            self.frame.chain.open(link);
        } else {
            let lens = match doc {
                Doc::Tag(id) if self.as_fields(id) => "fields",
                _ => "primary",
            };
            self.frame.chain.open(Link {
                address: Address::tag(&key),
                lens: lens.into(),
                selection: None,
                scope: self.loaded_map().map_or(Scope::Everywhere, |map| Scope::Level(map.to_owned())),
            });
        }
        // The level's tab shows the level: its scenario as a tag (Fields,
        // Bytes, Live, Patches) is the tag editor's, asked for from a tag list.
        if matches!(doc, Doc::Map)
            && let Some(i) = self.frame.chain.cursor
            && let Some(link) = self.frame.chain.links.get_mut(i)
            && super::TAG_LENSES.contains(&link.lens.as_str())
        {
            link.lens = "primary".into();
        }
        self.fields_lens_for(doc);
    }

    /// A tag opened as fields shows the field panel whatever lens its link
    /// remembered: an explicit Open as fields wins over the last visit's
    /// editor (a graph's Motion, which declines a tag marked as fields).
    fn fields_lens_for(&mut self, doc: Doc) {
        if let Doc::Tag(id) = doc
            && self.as_fields(id)
            && let Some(i) = self.frame.chain.cursor
            && let Some(link) = self.frame.chain.links.get_mut(i)
        {
            link.lens = "fields".into();
        }
    }

    /// After an open that put `doc` in front: the bench shows `doc` too, so
    /// the selected tab, the header and the work area name one document.
    /// A link already on `doc` (one a browser row or a reference hopped to,
    /// with its part and selection) is kept; otherwise the bench is brought
    /// to it as a tab click brings it ([`Self::focus_document_bench`]).
    pub(crate) fn bench_follows(&mut self, doc: Doc) {
        if self.front_doc() != Some(doc) {
            return;
        }
        let key = match doc {
            Doc::Map => self.scenario_key(),
            Doc::Tag(id) => self.tags.tag(id).map(|t| TagKey::new(t.group, &t.name)),
            _ => return,
        };
        let shows = key.is_some_and(|key| {
            self.frame
                .chain
                .current()
                .is_some_and(|l| matches!(&l.address, Address::Tag { key: held, .. } if *held == key))
        });
        if shows {
            self.fields_lens_for(doc);
        } else {
            self.focus_document_bench(doc);
        }
    }

    /// Run once a frame before the frame draws. A tag list's preview ask
    /// lasts until the open it asked for has run.
    pub fn sync_bench(&mut self) {
        self.sync_bench_links();
        self.frame.tab_open = super::TabOpen::Keep;
    }

    fn sync_bench_links(&mut self) {
        self.open_level();
        // A document with no address came to the front: back to Here,
        // unless the bench in front opened it (a HUD's or a screen's tool).
        let front = self.front_doc();
        if front != self.frame.front_seen {
            self.frame.front_seen = front;
            let brought = front
                .zip(self.frame.chain.current())
                .is_some_and(|(doc, link)| brought_by(link, doc));
            if front.is_some_and(off_chain) && !brought {
                self.frame.chain.restore(None);
            }
        }
        // A placement picked in Here: a hop to it from Here.
        let selected = match self.session.selection().as_slice() {
            [one] => Some(*one),
            _ => None,
        };
        if selected != self.frame.selection_seen {
            self.frame.selection_seen = selected;
            let map = places::here_map(self);
            match (selected, map) {
                (Some((kind, index)), Some(map)) => {
                    if let Some(address) = place_address(&map, kind, index) {
                        let showing = self.frame.chain.current().map(|l| &l.address);
                        if showing != Some(&address) {
                            let from = self.scenario_link();
                            self.frame.chain.restore(from);
                            self.frame.chain.hop(Link {
                                address: address.clone(),
                                lens: "primary".into(),
                                selection: None,
                                scope: Scope::Level(map),
                            });
                        }
                        self.frame.synced = Some(address);
                    }
                }
                (None, _) => {
                    // The selection cleared in Here: a placement's bench
                    // goes back to the scenario (to Here without one).
                    let place = self
                        .frame
                        .chain
                        .current()
                        .is_some_and(|l| matches!(&l.address, Address::Other { kind, .. } if kind == "place"));
                    if place {
                        let to = self.scenario_link();
                        self.frame.chain.restore(to);
                    }
                }
                _ => {}
            }
        }
        // A brush picked in the World or the Outline: a hop to its node, as a
        // placement's. Cleared, the bench goes back to the scenario.
        let picked = self.blockout.on.then(|| self.blockout.selected.clone()).flatten();
        if picked != self.frame.blockout_seen {
            self.frame.blockout_seen = picked.clone();
            match (picked, self.blockout.map().map(str::to_owned), places::here_map(self)) {
                (Some(id), Some(package), Some(map)) => {
                    let address = super::super::blockout_bench::address(&package, &id);
                    let showing = self.frame.chain.current().map(|l| &l.address);
                    if showing != Some(&address) {
                        let from = self.scenario_link();
                        self.frame.chain.restore(from);
                        self.frame.chain.hop(Link {
                            address: address.clone(),
                            lens: "primary".into(),
                            selection: None,
                            scope: Scope::Level(map),
                        });
                    }
                    self.frame.synced = Some(address);
                }
                (None, ..) => {
                    let brush = self
                        .frame
                        .chain
                        .current()
                        .is_some_and(|l| matches!(&l.address, Address::Other { kind, .. } if kind == "brush"));
                    if brush {
                        let to = self.scenario_link();
                        self.frame.chain.restore(to);
                    }
                }
                _ => {}
            }
        }
        // The link in front brought the app to it, once per arrival.
        let current = self.frame.chain.current().map(|l| l.address.clone());
        if current == self.frame.synced {
            return;
        }
        self.frame.synced = current.clone();
        match current {
            Some(Address::Tag { key, .. }) => {
                if !self.show_tag(&key) {
                    // A restored tag link waits for the level in flight or
                    // the Index still building: tried again next frame.
                    self.frame.synced = None;
                    return;
                }
                // The HUD and the Screen benches' tools show what the bench does.
                match fourcc_text(key.group).as_str() {
                    "nhdt" | "hudg" => self.show_hud(&key),
                    "wgit" => self.dispatch(crate::app::Action::UiPick(crate::app::Pick::retail(key.path.clone()))),
                    _ => {}
                }
            }
            Some(Address::Other { kind, rest }) if kind == "screen" => {
                let name = rest.rsplit('/').next().unwrap_or(&rest).to_owned();
                let states = self.ui_screens.all().into_iter().find(|(n, _)| *n == name).map(|(_, s)| s);
                if let Some(states) = states {
                    let state = states.first().cloned().unwrap_or_default();
                    self.dispatch(crate::app::Action::UiPick(crate::app::Pick::Native { screen: name, state }));
                }
            }
            // A hop to a brush picks it.
            Some(Address::Other { kind, rest }) if kind == "brush" => {
                if let Some((_, id)) = super::super::blockout_bench::parse(&rest) {
                    self.frame.blockout_seen = Some(id.to_owned());
                    self.blockout_pick(id);
                }
            }
            Some(Address::Other { kind, rest }) if kind == "place" => {
                if let Ok(Some(p)) = places::find(self, &rest) {
                    let at = (p.kind, p.index);
                    self.frame.selection_seen = Some(at);
                    if self.session.selection().as_slice() != [at] {
                        self.dispatch(crate::app::Action::Select(Some(at)));
                    }
                }
            }
            _ => {}
        }
    }

    /// Brings the HUD tool to the `nhdt` of `key`: the map that holds it
    /// opened (once), the HUD picked. A `hudg` has no picture of its own.
    fn show_hud(&mut self, key: &TagKey) {
        if fourcc_text(key.group) != "nhdt" {
            return;
        }
        let map = self
            .index()
            .ok()
            .and_then(|ix| ix.reach(&Address::tag(key)))
            .and_then(|maps| maps.into_iter().next());
        let Some(map) = map else {
            return;
        };
        if self.hud.opened.as_deref() != Some(map.as_str()) {
            self.hud_open_map(&map);
        }
        let id = self
            .hud
            .session
            .as_ref()
            .and_then(|s| s.huds.iter().find(|h| h.name == key.path).map(|h| h.id));
        if let Some(id) = id {
            self.dispatch(crate::app::Action::HudPick(id));
        }
    }

    /// Show a tag in the field panel: the open level's own copy when it
    /// holds one, else the first map's that does, read only. `false` while
    /// what would find it is not in yet (a level's open in flight, the
    /// Index still building): nothing is shown or logged, and the caller
    /// asks again. A tag no map holds once both are in is an error.
    pub(crate) fn show_tag(&mut self, key: &TagKey) -> bool {
        let text = format!("{}:{}", fourcc_text(key.group), key.path);
        if self.session.is_open() {
            self.sync_tags();
            if let Some(id) = tag_api::find_tag(&self.tags, &text) {
                self.tag_browse = None;
                if let Err(e) = self.navigate(NavAction::Open(vec![id])) {
                    self.error(e);
                    return true;
                }
                // A link created by focusing a tab already has that document.
                // Opening it again would turn a preview into a kept tab.
                if self.front_doc() != Some(Doc::Tag(id)) {
                    self.frame.front_seen = Some(Doc::Tag(id));
                    self.open_doc(Doc::Tag(id));
                    self.frame.front_seen = self.front_doc();
                }
                return true;
            }
        }
        // The level on its way in may hold it (Studio restores its tabs
        // while the last level reopens).
        if self.loading().is_some() {
            return false;
        }
        let map = match self.index() {
            Ok(ix) => ix.reach(&Address::tag(key)).and_then(|maps| maps.into_iter().next()),
            Err(not_ready) if not_ready.0["state"] == "building" => return false,
            Err(_) => None,
        };
        let Some(map) = map else {
            self.error(format!("{text}: no map holds it"));
            return true;
        };
        match self.open_browse(&map) {
            Ok(mut b) => {
                b.doc.selected = tag_api::find_tag(&b.doc, &text);
                self.tag_browse = Some(b);
            }
            Err(e) => self.error(format!("tags: {e}")),
        }
        true
    }
}
