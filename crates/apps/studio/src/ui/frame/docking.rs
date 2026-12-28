//! Destinations which share the shell with specialised screens. The shell
//! owns every rectangle, including the picture beside a tag and Inspect.
use super::*;
use crate::app::Doc;
use crate::app::shell::LinkPage;
use crate::ui::{kit, screens};
use crate::ui::kit::icon::Icon;
use crate::ui::shell::{Bars, Cx, Pane, Place, Screen, SharedPane, Status};

// The theme's icon-size test still imports this token.
#[cfg(test)]
pub(crate) const RAIL_W: f32 = theme::RAIL_W;

fn room(cx: &Cx<'_, '_>) -> Rect {
    Rect { pos: cx.ui.cursor_screen_pos(), size: cx.room }
}

/// Keep the hit in the chain, so a neighbour, Back and Forward all change
/// the same pane. A pick does not replace the World or its tool in hand.
pub(in crate::ui) struct Inspect;

impl SharedPane for Inspect {
    fn pane(&self) -> Pane {
        Pane::new("inspect", "Inspect", Icon::Eyedrop, Place::Right)
    }

    fn beside(&self, app: &App, _: Page) -> bool {
        level_panel::face(app).is_some()
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        if let Some(rest) = level_panel::face(cx.app).map(str::to_owned) {
            let at = room(cx);
            crate::ui::inspect::face_window(cx.ui, cx.app, at, &rest);
        }
    }
}

/// A world.object id includes the kind. Prefer the game's own row and
/// consult the mirror for a pick outside the current page or filter.
fn picked_object(app: &App, rest: &str) -> Option<String> {
    use agent_proto::{Kind, ObjectId};
    use crate::app::places;
    let handle = rest.strip_prefix("object/")?;
    let key = u32::from_str_radix(handle.trim_start_matches("0x"), 16).ok()?;
    if let Some(table) = &app.pairing.engine_live.objects.table
        && let Some(row) = table.value.rows.iter().find(|row| {
            ObjectId::parse(&row.id).is_some_and(|id| id.kind != Kind::Player && id.key == key)
        })
    {
        return Some(row.id.clone());
    }
    let sample = places::shown(app)?;
    if let Some(player) = sample.players.iter().find(|p| p.unit == Some(key)) {
        return Some(ObjectId { kind: Kind::Player, key: u32::from(player.index) }.to_string());
    }
    let object = sample.objects.iter().find(|o| o.id == key)?;
    let kind = match object.kind {
        0 => Kind::Actor,
        1 => Kind::Vehicle,
        7 => Kind::Machine,
        other => Kind::of_object_type(other)?,
    };
    Some(ObjectId { kind, key }.to_string())
}

impl Studio {
    /// Resolve a picked object in place. Adding a second hop here would
    /// send Back straight through the same redirect on every press.
    pub(super) fn follow_destination(&mut self, app: &mut App, actions: &mut Vec<Action>) {
        let current = app.frame.chain.current();
        let pick = current.and_then(|link| match &link.address {
            Address::Other { kind, rest } if kind == "game" && rest == "objects" => {
                link.selection.as_deref()?.strip_prefix("game:")
            }
            Address::Other { kind, rest } if kind == "game" && rest.starts_with("object/") => Some(rest.as_str()),
            _ => level_panel::face(app),
        });
        if self.inspected.as_deref() != pick {
            self.inspected = pick.map(str::to_owned);
            if let Some(rest) = self.inspected.as_deref() {
                if rest.starts_with("object/") {
                    let picked = picked_object(app, rest);
                    if picked.is_none() {
                        app.info("This object is no longer in the running game's list");
                    }
                    app.pairing.engine_live.select(picked);
                } else {
                    self.shell.reveal(app, "inspect");
                }
            }
        }
        let Some(link) = app.frame.chain.current() else { return };
        let Address::Other { kind, rest } = &link.address else { return };
        if kind == "cine" && app.level_tools() {
            if let Some((map, name)) = rest.split_once('/')
                && app.loaded_map() == Some(map)
            {
                let name = name.to_owned();
                if app.choose_level_tab(crate::app::level_tab::LevelTab::Cinematics) {
                    actions.push(Action::Cinematic(crate::app::cinematics::CinematicAction::Select(name)));
                }
            }
            return;
        }
        if kind != "game" || level_panel::face(app).is_some() || LinkPage::of(&link.address).is_some() {
            return;
        }
        let page = match link.lens.as_str() {
            "passes" => LinkPage::Rendering,
            "live" => LinkPage::Objects,
            _ if rest.starts_with("object/") => LinkPage::Objects,
            _ => LinkPage::Session,
        };
        let address = link.address.to_string();
        if let Some(link) = app.drawn_link_mut() {
            link.address = page.address("");
            link.lens = "primary".into();
            link.selection = Some(address);
        }
    }
}

/// Library reading links have no document tab. They also work with just
/// Home open, so the registry must try this before the landing page.
pub(in crate::ui) struct Reading;

impl Screen for Reading {
    fn id(&self) -> &'static str { "reading" }

    fn shows(&self, app: &App, _: Page) -> bool {
        matches!(app.drawn_link().map(|l| &l.address),
            Some(Address::Other { kind, .. }) if kind == "reference" || kind == "article")
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(frame::Link { address: Address::Other { kind, rest }, .. }) = cx.app.drawn_link().cloned() else { return };
        let studio = &mut *cx.studio;
        kit::pane::window::inset(cx.ui, &kind, cx.room, || {
            if kind == "reference" {
                studio.reference.draw(cx.ui, cx.app, cx.gpu, &studio.fonts, &rest);
            } else {
                studio.article.draw(cx.ui, cx.app, &studio.fonts, &rest);
            }
        });
    }
}

/// Editors supplied by other modules can use the standard tag bar and
/// related panes, even when their central view has its own drawing code.
pub(in crate::ui) struct Document {
    id: &'static str,
    tag: screens::tag::Tag,
}

impl Document {
    pub(in crate::ui) fn new(id: &'static str) -> Self {
        Self { id, tag: screens::tag::Tag::default() }
    }
}

fn editor(app: &App) -> &'static str {
    if let Some(frame::Link { address: Address::Tag { key, .. }, .. }) = app.drawn_link() {
        return match &key.group.0 {
            b"snd!" => "wave",
            b"lsnd" => "music",
            b"udlg" => "dialogue",
            b"sbsp" => "structure",
            _ => "document",
        };
    }
    match app.visible_doc() {
        Some(Doc::Forge) => "forge",
        Some(Doc::SourceAsset(_)) => "source",
        _ => "document",
    }
}

fn forge(cx: &mut Cx<'_, '_>) {
    if cx.app.forge_variants.open.is_none() {
        return unavailable(cx);
    }
    next(room(cx));
    let studio = &mut *cx.studio;
    crate::ui::forge_variant::window(
        cx.ui, cx.app, &mut studio.forge_variant, cx.actions,
        &mut studio.forge_palette, cx.gpu, &mut studio.map_list,
    );
}

fn tag(app: &App) -> bool {
    app.drawn_link().is_some_and(|l| matches!(l.address, Address::Tag { .. }))
}

fn world_beside(app: &App) -> bool {
    map_is_visible(app) && !repository(app) && (!tag(app) || app.frame.world_beside != Some(false))
}

impl Screen for Document {
    fn id(&self) -> &'static str { self.id }

    fn kept_as(&self, app: &App) -> &'static str {
        if tag(app) { "tag" } else { self.id }
    }

    fn shows(&self, app: &App, _: Page) -> bool {
        self.id == editor(app)
    }

    fn bars(&self, app: &App) -> Bars {
        Bars { tools: tag(app), strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        self.tag.tools(cx);
    }

    fn panes(&self, app: &App) -> Vec<Pane> {
        let mut panes = Vec::new();
        if world_beside(app) {
            if self.id == "forge" {
                panes.push(Pane::new("variant", "Forge variant", Icon::Settings, Place::Right).size(400.0));
            } else {
                panes.push(Pane::new("world", "World", Icon::Level, Place::Right).size(400.0));
            }
        }
        if tag(app) {
            panes.extend(self.tag.panes(app));
        }
        panes
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "world" => level_panel::picture(cx),
            "variant" => forge(cx),
            _ => self.tag.pane(id, cx),
        }
    }

    fn note(&self, app: &App, id: &str) -> Option<String> {
        if tag(app) { self.tag.note(app, id) } else { None }
    }

    fn status(&self, app: &App) -> Status {
        if tag(app) { self.tag.status(app) } else { Status::default() }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if tag(cx.app) { self.tag.pressed(id, cx); }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        if self.id == "forge" {
            return if world_beside(cx.app) { level_panel::picture(cx) } else { forge(cx) };
        }
        let ui = cx.ui;
        let at = room(cx);
        let app = &mut *cx.app;
        let studio = &mut *cx.studio;
        if app.pairing.input.captured() && !app.game_window.popped() && app.frame.panes.rect("world").is_none() {
            app.pairing.input.request_release();
        }
        match app.drawn_link().cloned() {
            Some(frame::Link { address: Address::Tag { key, .. }, lens, .. }) => {
                match (&key.group.0, lens.as_str()) {
                    (b"snd!", "primary") => {
                        if let Some(id) = crate::ui::sound::shown_id(app, &key) {
                            let _ = app.sound_read(id);
                        }
                        next(at);
                        crate::ui::sound::window(ui, app, &mut studio.sound, &key);
                    }
                    (b"lsnd", "primary") => {
                        next(at);
                        crate::ui::music::window(ui, app, &mut studio.music, &key);
                    }
                    (b"sbsp", "primary") => {
                        kit::pane::window::inset(ui, "##structure", at.size, || {
                            crate::ui::bsp_summary::draw(ui, app, &key, cx.actions);
                        });
                    }
                    // Dialogue references open on their fields. A lens change
                    // from the bar takes effect in the very same frame.
                    _ => self.tag.document(cx),
                }
            }
            Some(frame::Link { address, lens, .. }) if lens == "live" => {
                kit::pane::window::inset(ui, "##live-values", at.size, || live_rows(ui, app, &address));
            }
            Some(frame::Link { address: Address::Other { .. }, lens, .. }) if lens == "changes" => {
                studio.play.waiting(ui, app, at.size, cx.focused);
            }
            _ => match app.visible_doc() {
                Some(doc @ Doc::SourceAsset(_)) => {
                    kit::pane::window::inset(ui, "##source-item", at.size, || {
                        crate::ui::source_view::draw(ui, app, doc, cx.actions, &mut studio.play.play, &studio.grip_view);
                    });
                }
                _ => unavailable(cx),
            },
        }
    }
}

fn unavailable(cx: &mut Cx<'_, '_>) {
    let title = cx.app.drawn_link().map_or_else(|| cx.app.page_title(cx.page), |l| frame::short_name(&l.address));
    if kit::feedback::empty_keyed(cx.ui, "document-home", Icon::Info, &format!("Cannot open {title}"),
        "Choose another item from Home or go back to the last document.",
        Some(("Home", "Shows your levels and recent documents", tips::Bound::Shell(crate::app::shortcuts::Command::Home))), cx.room)
    {
        cx.actions.push(Action::ShowHome);
    }
}
