//! The scenario name, workspace tabs (World, Scripts, Cinematics, Tags),
//! the link pages (VR, Engine, Films, Packages, Strings, Fonts) and the open
//! documents share one strip in shell.tabs order
//! (docs/apps/studio/studio-redesign.md, "The document strip"). The lit tab
//! is the page in front of the frame's one description (`App::front_page`,
//! docs/apps/studio/frame.md, "Pages and focus"), the page the body draws.
//! The level menu is on the global bar (`bar::draw`).
mod fit;
mod paint;
mod words;

use dear_imgui_rs::{MouseButton, StyleColor, StyleVar, Ui, WindowFlags};

use super::{controls, frame};
use crate::app::interact::Payload;
use crate::app::level_tab::LevelTab;
use crate::app::shell::{LinkPage, Page};
use crate::app::{Action, App, Doc};
use crate::theme;
use crate::theme::type_glyph::Glyph;
use crate::ui::interact;

pub(super) const WINDOW: &str = "##document-tabs";
/// The switch's words.
const MAP_HOME: &str = "World";
const TAGS_HOME: &str = "Tags";
const SCRIPTS: &str = "Scripts";
const CINEMATICS: &str = "Cinematics";
/// The strip's width under which the chain's links are left out.
const CHAIN_NEEDS: f32 = 640.0;
/// The gap after the switch, with the rule in its middle.
const HOME_RULE: f32 = 13.0;
/// The gap between the switch and the map's name.
const NOTE_GAP: f32 = 20.0;
/// The widest a document's name or the map's name is drawn.
const TAB_TEXT_MAX: f32 = 160.0;
const NOTE_MAX: f32 = 200.0;

/// Where a switch goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Go {
    World,
    Tags,
    Scripts,
    Cinematics,
    Link(LinkPage),
}

/// One workspace of the switch.
struct Switch {
    go: Go,
    word: &'static str,
    id: String,
    glyph: Glyph,
    on: bool,
    tip: String,
}

/// Draw the workspace switch and the documents. An empty Home has no strip.
pub(super) fn draw(ui: &Ui, app: &mut App, fonts: &theme::Fonts, top: f32, actions: &mut Vec<Action>) -> f32 {
    app.frame.hovered = None;
    if app.frame.home && app.tabs().is_empty() {
        return 0.0;
    }
    let viewport = ui.main_viewport();
    let [x, y] = viewport.work_pos();
    let height = theme::control_h();
    let rect = frame::Rect {
        pos: [x, y + top],
        size: [viewport.work_size()[0], height + 2.0 * theme::STRIP_INSET_Y],
    };
    let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
    let _pad = ui.push_style_var(StyleVar::WindowPadding([super::bar::EDGE, theme::STRIP_INSET_Y]));
    let _border = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
    let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BAR_BG);
    frame::pinned(
        ui.window(WINDOW),
        rect,
        WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE,
    )
    .build(|| {
        let mut room = ui.content_region_avail()[0];
        // The chain's links keep the strip's right end, when it is wide
        // enough for both; the tabs overflow into the +n menu before they
        // take the links' room or leave the window.
        let crumbs = if app.frame.home { Vec::new() } else { super::chain_row::links(app) };
        let chain_w = if crumbs.len() < 2 || room < CHAIN_NEEDS { 0.0 } else { (room * 0.3).clamp(120.0, 260.0).round() };
        room -= chain_w;
        let docs = app.tabs();
        // The map is the World switch's; the documents leave it out.
        let map_at = docs.iter().position(|tab| tab.doc == Doc::Map);
        let doc_label = |doc| match doc {
            Doc::Map => app.doc_title(doc),
            _ => app.doc_id(doc),
        };
        // The window title names the front tab the same way (`App::tab_names`).
        let names: Vec<String> = app.tab_names().into_iter().map(|(_, name)| name).collect();
        // A cut name keeps its extension (`.bitm`): the stem is elided in
        // its middle. Names are cut only when the tabs do not all fit whole
        // (below).
        let mut labels: Vec<_> = names.iter().map(|name| theme::fit_middle(ui, name, TAB_TEXT_MAX)).collect();
        let scopes: Vec<_> = docs.iter().map(|tab| app.tab_scope(tab.doc)).collect();
        // A tag's tab carries its type glyph, and a warning when it is shared.
        let marks: Vec<(Option<Glyph>, Option<&'static str>)> = docs
            .iter()
            .zip(&scopes)
            .map(|(tab, scope)| match tab.doc {
                Doc::Tag(id) => (app.tags.tag(id).map(|t| theme::type_glyph::tag(t.group)), words::chip(scope.as_ref())),
                Doc::Map => (Some(theme::type_glyph::level_tab(LevelTab::Outliner)), None),
                _ => (None, None),
            })
            .collect();
        let spacing = ui.clone_style().item_spacing()[0];
        let tab_width = |label: &str, (glyph, chip): (Option<Glyph>, Option<&str>)| match (glyph, chip) {
            (None, None) => controls::button_width(ui, label),
            _ => theme::document_tab_marked_width(ui, label, glyph, chip) + spacing,
        };
        let mut widths: Vec<_> = labels.iter().zip(&marks).map(|(label, mark)| tab_width(label.as_str(), *mark)).collect();
        if let Some(i) = map_at {
            widths[i] = 0.0;
        }
        let whole: Vec<f32> = names
            .iter()
            .zip(&marks)
            .enumerate()
            .map(|(i, (name, mark))| if Some(i) == map_at { 0.0 } else { tab_width(name.as_str(), *mark) })
            .collect();
        // The page in front: the one the body draws and `shell.tabs` names.
        let page = app.front_page();
        let front = match page {
            Page::Doc(doc) => Some(doc),
            Page::World | Page::Scripts | Page::Cinematics => Some(Doc::Map),
            _ => None,
        };

        // The switch, in the strip's order (`App::strip_pages`): World and
        // the map's Scripts and Cinematics (while a map is open), Tags,
        // then the link pages open.
        let level_tools = map_at.is_some() && app.session.is_open() && app.loaded_halo1().is_none();
        let in_cine = page == Page::Cinematics;
        let in_scripts = page == Page::Scripts;
        let in_tags = page == Page::Tags;
        let in_map = page == Page::World;
        let map_name = map_at.map(|_| doc_label(Doc::Map));
        let mut switches = Vec::new();
        if let (Some(i), Some(name)) = (map_at, &map_name) {
            switches.push(Switch {
                go: Go::World,
                word: MAP_HOME,
                id: format!("document-{:?}", Doc::Map),
                glyph: marks[i].0.unwrap_or(theme::type_glyph::level_tab(LevelTab::Outliner)),
                on: in_map,
                tip: format!("World: {name}, what it places and the tags it holds\nPinned: File > Close scenario closes it"),
            });
        }
        if level_tools {
            switches.push(Switch {
                go: Go::Scripts,
                word: SCRIPTS,
                id: "document-scripts".to_owned(),
                glyph: theme::type_glyph::level_tab(LevelTab::Scripts),
                on: in_scripts,
                tip: "Scripts: HaloScript for this scenario \u{b7} the command bar's Rules script editor for .rules".to_owned(),
            });
            switches.push(Switch {
                go: Go::Cinematics,
                word: CINEMATICS,
                id: "document-cinematics".to_owned(),
                glyph: theme::type_glyph::level_tab(LevelTab::Cinematics),
                on: in_cine,
                tip: "Cinematics: this scenario\u{2019}s shots, camera and timeline".to_owned(),
            });
        }
        switches.push(Switch {
            go: Go::Tags,
            word: TAGS_HOME,
            id: "home-tags".to_owned(),
            glyph: theme::type_glyph::tags_home(),
            on: in_tags,
            tip: "Tags: every tag across the maps and packages, with filters and previews (Content > Tags)".to_owned(),
        });
        // The link pages, in the order they opened (`App::strip_pages`).
        for link in app.strip_pages().into_iter().filter_map(|p| match p {
            Page::Link(link) => Some(link),
            _ => None,
        }) {
            switches.push(Switch {
                go: Go::Link(link),
                word: link.title(),
                id: format!("page-{}", link.key()),
                glyph: theme::type_glyph::address(&link.address("")),
                on: page == Page::Link(link),
                tip: format!("{}\nMiddle-click to close \u{b7} right-click for more", link_tip(link)),
            });
        }
        let full: Vec<_> = switches.iter().map(|s| theme::document_tab_marked_width(ui, s.word, Some(s.glyph), None)).collect();
        let icon: Vec<_> = switches.iter().map(|s| theme::document_tab_marked_width(ui, "", Some(s.glyph), None)).collect();
        let current = switches.iter().position(|s| s.on);
        // Measure in the same weight we draw. Keep the file extension and
        // the identifying tail of long store paths when the name is elided.
        let scenario = map_name.as_ref().filter(|_| !app.frame.home).map(|name| {
            let dirty = if app.doc_dirty(Doc::Map) { "* " } else { "" };
            format!("{dirty}{name}.scenario")
        });
        let (note_text, note_w) = if let Some(name) = &scenario {
            let _font = ui.push_font(fonts.bold);
            let text = theme::fit_middle(ui, name, NOTE_MAX);
            let width = ui.calc_text_size(&text)[0] + NOTE_GAP;
            (text, width)
        } else {
            (String::new(), 0.0)
        };
        // Every tab at its whole name fits beside the switches and the
        // map's name: no name is cut to the compact width.
        let switches_w = full.iter().sum::<f32>() + theme::SEGMENT_GAP * full.len().saturating_sub(1) as f32;
        if whole.iter().sum::<f32>() + switches_w + note_w + HOME_RULE <= room {
            labels = names.clone();
            widths = whole;
        }
        let others = docs.len() - usize::from(map_at.is_some());
        let more_w = if others > 1 { controls::menu_width(ui, "+99") } else { 0.0 };
        let front_at = front.and_then(|doc| docs.iter().position(|tab| tab.doc == doc)).filter(|&i| Some(i) != map_at);
        let plan = fit::plan(&fit::Need {
            full: &full,
            icon: &icon,
            current,
            gap: theme::SEGMENT_GAP,
            note: note_w,
            all: widths.iter().sum(),
            front: front_at.map(|i| widths[i]),
            more: more_w,
            room: room - HOME_RULE,
        });
        room -= plan.switches + HOME_RULE + if plan.note { note_w } else { 0.0 };
        // Too narrow even with glyphs alone: the front tab's name is cut so
        // the tab stays on the strip.
        if let (Some(i), Some(max)) = (front_at, plan.front_max)
            && widths[i] > max
        {
            let chrome = widths[i] - ui.calc_text_size(&labels[i])[0];
            labels[i] = theme::fit_middle(ui, &names[i], (max - chrome).max(fit::MIN_FRONT * 0.5));
            widths[i] = tab_width(labels[i].as_str(), marks[i]);
        }

        let mut start = ui.cursor_screen_pos();
        if plan.note {
            let _font = ui.push_font(fonts.bold);
            // Center the title inside the control row. Moving the line
            // itself down also displaces every SameLine after World.
            ui.align_text_to_frame_padding();
            controls::readout(ui, &note_text, Some(theme::TEXT));
            ui.set_item_tooltip(scenario.as_deref().unwrap_or_default());
            start[0] += note_w;
            paint::rule(start[0] - NOTE_GAP * 0.5, start[1], height);
            ui.same_line_with_spacing(0.0, NOTE_GAP);
            ui.set_cursor_screen_pos(start);
        }
        let mut go = None;
        let mut closing = None;
        for (i, s) in switches.iter().enumerate() {
            if i > 0 {
                ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
            }
            let word = if plan.words.shows(i, current) { s.word } else { "" };
            // A glyph alone keeps its word as the control's hidden name,
            // so the probe and agents still find it by what it says.
            let name = if word.is_empty() { format!("##{}", s.word) } else { word.to_owned() };
            if controls::document_tab_marked(ui, &name, &s.id, s.on, Some(s.glyph), None, false) {
                go = Some(s.go);
            }
            let tip = if word.is_empty() { s.tip.clone() } else { s.tip.split_once(": ").map_or(s.tip.clone(), |(_, rest)| capitalised(rest)) };
            ui.set_item_tooltip(tip);
            if s.go == Go::World {
                // A tag dragged from Tags onto World opens the map, to drop it there.
                if in_tags && interact::dragging_over(ui, |p| matches!(p, Payload::Tag(_))) {
                    go = Some(Go::World);
                }
            }
            // A middle-click or Close page closes what the strip may: a
            // link page leaves it; World is pinned and offers neither.
            let switch_page = match s.go {
                Go::World => Some(Page::World),
                Go::Link(link) => Some(Page::Link(link)),
                Go::Tags | Go::Scripts | Go::Cinematics => None,
            };
            if let Some(close) = switch_page.and_then(close_from_strip) {
                if ui.is_item_clicked_with_button(MouseButton::Middle) {
                    closing = Some(close);
                }
                if let Some(_popup) = ui.begin_popup_context_item()
                    && ui.menu_item("Close page")
                {
                    closing = Some(close);
                }
            }
        }
        let rule_x = start[0] + plan.switches;
        // Only position the next item if a document or its overflow menu follows.
        if others > 0 {
            paint::rule(rule_x + HOME_RULE * 0.5, start[1], height);
            ui.same_line_with_spacing(0.0, HOME_RULE);
            ui.set_cursor_screen_pos([ui.cursor_screen_pos()[0], start[1]]);
        }

        // The documents.
        let overflow = others > 0 && widths.iter().sum::<f32>() > room;
        let shown = if overflow {
            let active = docs.iter().position(|tab| Some(tab.doc) == front).unwrap_or(0);
            fit::visible(&widths, active, room - controls::menu_width(ui, "+99"))
        } else {
            0..docs.len()
        };
        let mut pin = None;
        let mut drawn = Vec::new();
        for i in shown.clone().filter(|&i| Some(i) != map_at) {
            if !drawn.is_empty() {
                ui.same_line();
            }
            let doc = docs[i].doc;
            let preview = docs[i].preview;
            let (glyph, chip) = marks[i];
            let id = format!("document-{doc:?}");
            let on = front == Some(doc);
            let clicked = match (glyph, chip) {
                (None, None) => controls::document_tab(ui, &labels[i], &id, on),
                _ => controls::document_tab_marked(ui, &labels[i], &id, on, glyph, chip, preview),
            };
            if let Some(chip) = chip {
                paint::shared_chip(ui, chip);
            }
            let hovered = ui.is_item_hovered();
            drawn.push(paint::Drawn { min: ui.item_rect_min(), max: ui.item_rect_max(), lit: on || hovered || ui.is_item_active() });
            if clicked {
                actions.push(Action::FocusDoc(doc));
            }
            if hovered {
                let note = words::tab_note(scopes[i].as_ref(), app.doc_dirty(doc), preview);
                if let Doc::Tag(id) = doc
                    && let Some(tag) = app.tags.tag(id)
                {
                    let key = tags::repo::TagKey::new(tag.group, &tag.name);
                    super::tags::preview::offer(ui, &key, &note);
                } else {
                    ui.set_item_tooltip(format!("{} · {}", doc_label(doc), note.lines().collect::<Vec<_>>().join(" · ")));
                }
                if preview && ui.is_mouse_double_clicked(MouseButton::Left) {
                    pin = Some(doc);
                }
            }
            let close = close_from_strip(Page::Doc(doc));
            if let Some(close) = close
                && ui.is_item_clicked_with_button(MouseButton::Middle)
            {
                closing = Some(close);
            }
            if let Some(_popup) = ui.begin_popup_context_item() {
                if preview && ui.menu_item("Keep open") {
                    pin = Some(doc);
                }
                if let Some(close) = close
                    && ui.menu_item("Close page")
                {
                    closing = Some(close);
                }
                // Each dirty document owns its save prompt. Never queue
                // several prompts in one frame or close the scenario here.
                let saved = docs.iter().map(|t| t.doc)
                    .filter(|&d| d != doc && d != Doc::Map && !app.doc_dirty(d));
                if saved.clone().next().is_some() && ui.menu_item("Close other saved documents") {
                    actions.extend(saved.map(Action::CloseDoc));
                }
            }
        }
        paint::draw_hairlines(&drawn);
        if overflow {
            if !drawn.is_empty() {
                ui.same_line();
            }
            let hidden = fit::hidden_tabs(docs.len(), map_at, &shown);
            let picked = controls::rich_menu(ui, &format!("+{hidden}"), "document-overflow", "All open documents", || {
                docs.iter()
                    .zip(&marks)
                    .zip(&scopes)
                    .map(|((tab, (glyph, _)), scope)| {
                        let doc = tab.doc;
                        let explain = words::menu_explain(scope.as_ref(), &app.doc_title(doc), app.doc_dirty(doc));
                        let icon = (*glyph).map_or(theme::icon::FILE, |(shape, _)| shape);
                        controls::MenuItem::new(doc, format!("{doc:?}"), icon, doc_label(doc), explain)
                            .current(Some(doc) == front)
                            .row()
                    })
                    .collect()
            });
            if let Some(doc) = picked {
                actions.push(Action::FocusDoc(doc));
            }
        }
        if chain_w > 0.0 {
            let right = ui.window_size()[0] - super::bar::EDGE;
            ui.same_line_with_pos(right - chain_w);
            super::chain_row::draw(ui, app, &crumbs, right);
        }
        if let Some(doc) = pin {
            app.pin_doc(doc);
        }
        // A switch opens its page by key, through the one resolver
        // (`App::open_page`), as `shell.open` and the keyboard do.
        let key = go.map(|go| match go {
            Go::World => "world".to_owned(),
            Go::Scripts => app.page_key(Page::Scripts),
            Go::Cinematics => app.page_key(Page::Cinematics),
            Go::Tags => "tags".to_owned(),
            Go::Link(link) => link.key().to_owned(),
        });
        if let Some(key) = key
            && let Err(why) = app.open_page(&key)
        {
            app.error(why);
        }
        match closing {
            Some(StripClose::Doc(doc)) => actions.push(Action::CloseDoc(doc)),
            Some(StripClose::Link(link)) => app.close_link_page(link),
            None => {}
        }
    });
    rect.size[1]
}

/// `text` with its first letter upper case: a switch's tooltip without its
/// leading word, when the switch already shows the word.
fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

/// What closing a page from the strip does (a middle-click, **Close
/// page**): a document's tab closes, its editor asking about unsaved
/// edits first; a link page leaves the strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StripClose {
    Doc(Doc),
    Link(LinkPage),
}

/// The close the strip offers on `page`, if any. World is pinned: the
/// strip never closes it, and the scenario closes from File > Close
/// scenario. The Tags home and the level's Scripts and Cinematics stay too.
fn close_from_strip(page: Page) -> Option<StripClose> {
    match page {
        Page::World | Page::Doc(Doc::Map) => None,
        Page::Doc(doc) => Some(StripClose::Doc(doc)),
        Page::Link(link) => Some(StripClose::Link(link)),
        Page::Home | Page::Tags | Page::Scripts | Page::Cinematics => None,
    }
}

/// A link page's tooltip, its word first.
fn link_tip(link: LinkPage) -> &'static str {
    match link {
        LinkPage::Vr => "VR: poses and the headset view of the paired game",
        LinkPage::Session => "Session: the paired game's level, process, code and players",
        LinkPage::Rendering => "Rendering: the paired game's passes, frame timing and GPU memory",
        LinkPage::Objects => "Objects: the paired game's object table, pools and memory",
        LinkPage::Devices => "Devices: build, install and debug apps for Apple devices, Quest and Xbox",
        LinkPage::Imports => "Imports: Halo 1, Halo 3 and Campaign Evolved conversions and their gaps",
        LinkPage::Pose => "Pose: pose a character's bones and face and see it drawn",
        LinkPage::Extract => "Extract: tags out as glb, wav, png and json files",
        LinkPage::Films => "Captures: the films and screenshots of this machine's game",
        LinkPage::Packages => "Packages: the packages the open scenario writes to",
        LinkPage::Strings => "Strings: the string tables",
        LinkPage::Fonts => "Fonts: the fonts the menus and the HUD draw with",
        LinkPage::Make => "Make: each kind's Classic and AI makers, and the one chosen",
        LinkPage::ImageEditor => "Image editor: generate and edit a bitmap's picture",
        LinkPage::ModelEditor => "Model editor: the model section in edit mode",
        LinkPage::History => "History: the project's commits, branches and restores",
        LinkPage::Clouds => "Clouds: the open scenario's cloud layers",
        LinkPage::Shortcuts => "Keyboard shortcuts: every key, from the one shortcut table",
        LinkPage::NewPicture => "New picture: make a picture with Codex and keep it in a package",
        LinkPage::GenerateLightmaps => "Generate lightmaps: bake this map, some maps or every map, and the queue's progress",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worded_switch_drops_its_word_from_the_tooltip() {
        assert_eq!(capitalised("every tag across the maps"), "Every tag across the maps");
        assert_eq!(capitalised(""), "");
    }

    /// World is pinned: no middle-click, no Close page, whether it is the
    /// World switch or the map's own tab (docs/apps/studio/frame.md,
    /// "Pages and focus").
    #[test]
    fn the_strip_never_closes_world() {
        assert_eq!(close_from_strip(Page::World), None);
        assert_eq!(close_from_strip(Page::Doc(Doc::Map)), None);
        for fixed in [Page::Home, Page::Tags, Page::Scripts, Page::Cinematics] {
            assert_eq!(close_from_strip(fixed), None, "{fixed:?}");
        }
        assert_eq!(close_from_strip(Page::Doc(Doc::Playlists)), Some(StripClose::Doc(Doc::Playlists)));
        for link in LinkPage::ALL {
            assert_eq!(close_from_strip(Page::Link(link)), Some(StripClose::Link(link)));
            let tip = link_tip(link);
            assert!(tip.starts_with(&format!("{}: ", link.title())), "{tip}");
        }
    }
}
