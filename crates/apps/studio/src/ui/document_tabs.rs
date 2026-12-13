//! The one tab strip below the global bar: the workspace switch (World,
//! Tags, Scripts, Cinematics, Devices) in a recessed well at its left, the open
//! scenario's name, a rule, then the open documents in shell.tabs order
//! (docs/apps/studio/studio-redesign.md, "The document strip").
//! The level menu is on the global bar (`bar::draw`).
mod fit;
mod paint;
mod words;

use dear_imgui_rs::{MouseButton, StyleColor, StyleVar, Ui, WindowFlags};

use super::{controls, frame, workspace::WorkspaceUi};
use crate::app::interact::Payload;
use crate::app::level_tab::LevelTab;
use crate::app::{Action, App, Doc};
use crate::device_build::State;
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
const NOTE_GAP: f32 = 8.0;
/// The widest a document's name or the map's name is drawn.
const TAB_TEXT_MAX: f32 = 160.0;
const NOTE_MAX: f32 = 150.0;

/// Where a switch goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Go {
    Home,
    Devices,
    World,
    Tags,
    Scripts,
    Cinematics,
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

/// The job stays visible after switching back to the editor. In a tight
/// strip only the tinted icon remains, with the full status on hover.
fn device_status(state: State) -> (Option<&'static str>, [f32; 4]) {
    match state {
        State::Idle => (None, theme::DIM),
        State::Running => (Some("Running"), theme::ACCENT),
        State::Cancelling => (Some("Stopping"), theme::WARN),
        State::Succeeded => (Some("Done"), theme::OK),
        State::Failed => (Some("Failed"), theme::ERROR),
        State::Cancelled => (Some("Cancelled"), theme::DIM),
    }
}

/// Draw the workspace switch and the documents, including Devices on an empty Home.
pub(super) fn draw(ui: &Ui, app: &mut App, workspace: &mut WorkspaceUi, top: f32, actions: &mut Vec<Action>) -> f32 {
    app.frame.hovered = None;
    let viewport = ui.main_viewport();
    let [x, y] = viewport.work_pos();
    let height = theme::control_h();
    let rect = frame::Rect {
        pos: [x, y + top],
        size: [viewport.work_size()[0], height],
    };
    let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
    let _pad = ui.push_style_var(StyleVar::WindowPadding([super::bar::EDGE, 0.0]));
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
        let names: Vec<_> = docs
            .iter()
            .map(|tab| {
                let title = app.doc_title(tab.doc);
                if app.doc_dirty(tab.doc) { format!("* {title}") } else { title }
            })
            .collect();
        let mut labels: Vec<_> = names.iter().map(|name| controls::fit_text(ui, name, TAB_TEXT_MAX)).collect();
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
        let front = app.front_doc().filter(|_| {
            !app.frame.home
                && app.browsing().is_none()
                && (!app.frame.repository || app.frame.chain.current().is_some())
        });

        // The switch: World (while a map is open), Tags, then the map's
        // Scripts and Cinematics.
        let level_tools = map_at.is_some() && app.session.is_open() && app.loaded_halo1().is_none();
        let in_cine = level_tools && frame::cinematics_in_front(app);
        let in_scripts = level_tools && frame::scripts_in_front(app);
        let in_tags = app.frame.repository && !app.frame.home;
        let in_map = !in_cine && !in_scripts && front == Some(Doc::Map) && !in_tags;
        let map_name = map_at.map(|_| doc_label(Doc::Map));
        let mut switches = Vec::new();
        if let (Some(i), Some(name)) = (map_at, &map_name) {
            switches.push(Switch {
                go: Go::World,
                word: MAP_HOME,
                id: format!("document-{:?}", Doc::Map),
                glyph: marks[i].0.unwrap_or(theme::type_glyph::level_tab(LevelTab::Outliner)),
                on: in_map,
                tip: format!("World: {name}, what it places and the tags it holds\nMiddle-click to close \u{b7} right-click for more"),
            });
        }
        if app.frame.home && docs.is_empty() && !app.frame.repository {
            switches.push(Switch {
                go: Go::Home,
                word: "Home",
                id: "document-home".to_owned(),
                glyph: (theme::icon::FOLDER, theme::DIM),
                on: !app.frame.devices,
                tip: "Home: open maps, tags, packages and game types".to_owned(),
            });
        } else {
            switches.push(Switch {
                go: Go::Tags,
                word: TAGS_HOME,
                id: "home-tags".to_owned(),
                glyph: theme::type_glyph::tags_home(),
                on: in_tags && app.frame.chain.current().is_none(),
                tip: "Tags: every tag across the maps and packages, with filters and previews (Content > Tags)".to_owned(),
            });
        }
        if level_tools {
            switches.push(Switch {
                go: Go::Scripts,
                word: SCRIPTS,
                id: "document-scripts".to_owned(),
                glyph: theme::type_glyph::level_tab(LevelTab::Scripts),
                on: in_scripts,
                tip: "Scripts: HaloScript for this scenario \u{b7} Content > Game types for .rules".to_owned(),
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
        let (badge, tint) = device_status(app.device_build.state);
        let tip = if let Some(status) = badge {
            format!("Devices: {status} · {}\nOpen the device log", app.device_build.command)
        } else {
            "Devices: build, install and debug apps for Apple devices, Quest and Xbox".to_owned()
        };
        switches.push(Switch {
            go: Go::Devices,
            word: "Devices",
            id: "document-devices".to_owned(),
            glyph: (theme::icon::PACKAGE, tint),
            on: app.frame.home && app.frame.devices,
            tip,
        });
        let chip = |s: &Switch| if s.go == Go::Devices { badge } else { None };
        let full: Vec<_> = switches.iter().map(|s| theme::document_tab_marked_width(ui, s.word, Some(s.glyph), chip(s))).collect();
        let icon: Vec<_> = switches.iter().map(|s| theme::document_tab_marked_width(ui, "", Some(s.glyph), None)).collect();
        let current = switches.iter().position(|s| s.on);
        let note_text = map_name.as_deref().filter(|_| !app.frame.home).map(|name| controls::fit_text(ui, name, NOTE_MAX));
        let note_w = note_text.as_deref().map_or(0.0, |t| NOTE_GAP + ui.calc_text_size(t)[0]);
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
            labels[i] = controls::fit_text(ui, &names[i], (max - chrome).max(fit::MIN_FRONT * 0.5));
            widths[i] = tab_width(labels[i].as_str(), marks[i]);
        }

        // The switch, in its well.
        let start = ui.cursor_screen_pos();
        paint::switch_well(start, plan.switches, height);
        let mut go = None;
        for (i, s) in switches.iter().enumerate() {
            if i > 0 {
                ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
            }
            let word = if plan.words.shows(i, current) { s.word } else { "" };
            let badge = if word.is_empty() { None } else { chip(s) };
            if controls::document_tab_marked(ui, word, &s.id, s.on, Some(s.glyph), badge, false) {
                go = Some(s.go);
            }
            let tip = if word.is_empty() { s.tip.clone() } else { s.tip.split_once(": ").map_or(s.tip.clone(), |(_, rest)| capitalised(rest)) };
            ui.set_item_tooltip(tip);
            if s.go == Go::World {
                // A tag dragged from Tags onto World opens the map, to drop it there.
                if in_tags && interact::dragging_over(ui, |p| matches!(p, Payload::Tag(_))) {
                    go = Some(Go::World);
                }
                if ui.is_item_clicked_with_button(MouseButton::Middle) {
                    actions.push(Action::CloseDoc(Doc::Map));
                }
                if let Some(_popup) = ui.begin_popup_context_item()
                    && ui.menu_item("Close document")
                {
                    actions.push(Action::CloseDoc(Doc::Map));
                }
            }
        }
        let mut rule_x = start[0] + plan.switches;
        if let Some(note) = note_text.as_deref().filter(|_| plan.note) {
            ui.same_line_with_spacing(0.0, NOTE_GAP);
            let text_h = ui.calc_text_size(note)[1];
            ui.set_cursor_screen_pos([ui.cursor_screen_pos()[0], start[1] + ((height - text_h) * 0.5).round()]);
            controls::readout(ui, note, Some(theme::FAINT));
            ui.set_item_tooltip("The open scenario: World shows it");
            rule_x = ui.item_rect_max()[0];
        }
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
            if ui.is_item_clicked_with_button(MouseButton::Middle) {
                actions.push(Action::CloseDoc(doc));
            }
            if let Some(_popup) = ui.begin_popup_context_item() {
                if preview && ui.menu_item("Keep open") {
                    pin = Some(doc);
                }
                if ui.menu_item("Close document") {
                    actions.push(Action::CloseDoc(doc));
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
        match go {
            Some(Go::Home) => {
                app.frame.devices = false;
                workspace.home();
            }
            Some(Go::Devices) => workspace.device_builds(app),
            Some(Go::World) => {
                if matches!(app.level_tab(), Some(LevelTab::Cinematics | LevelTab::Scripts)) {
                    app.choose_level_tab(LevelTab::Outliner);
                } else {
                    frame::show_map(app);
                }
            }
            Some(Go::Scripts) => {
                app.choose_level_tab(LevelTab::Scripts);
            }
            Some(Go::Cinematics) => {
                app.choose_level_tab(LevelTab::Cinematics);
            }
            Some(Go::Tags) => frame::show_repository(app),
            None => {}
        }
    });
    height
}

/// `text` with its first letter upper case: a switch's tooltip without its
/// leading word, when the switch already shows the word.
fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_build_badge_distinguishes_live_and_finished_jobs() {
        assert!(device_status(State::Idle).0.is_none());
        assert_eq!(device_status(State::Running).0, Some("Running"));
        assert_eq!(device_status(State::Cancelling).0, Some("Stopping"));
        assert_eq!(device_status(State::Succeeded), (Some("Done"), theme::OK));
        assert_eq!(device_status(State::Failed), (Some("Failed"), theme::ERROR));
        assert_eq!(device_status(State::Cancelled).0, Some("Cancelled"));
    }

    #[test]
    fn a_worded_switch_drops_its_word_from_the_tooltip() {
        assert_eq!(capitalised("every tag across the maps"), "Every tag across the maps");
        assert_eq!(capitalised(""), "");
    }
}
