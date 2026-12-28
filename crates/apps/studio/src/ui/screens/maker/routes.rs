//! Make's choice of kind and the starting points outside the Picture maker.

use std::collections::{BTreeSet, HashSet};

use dear_imgui_rs::{Key, PopupQueryFlags, Ui};

use super::Start;
use crate::app::commands::catalogue;
use crate::app::voices::ANNOUNCER;
use crate::app::{Action, App, Doc};
use crate::asset_maker::Route as MakerRoute;
use crate::ui::interact;
use crate::ui::kit::card::{Card, picture};
use crate::ui::kit::field::Search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::{focus, start, words};
use crate::ui::screens::game_type;
use crate::ui::screens::parts::facts::band;
use crate::ui::shell::Cx;

#[derive(Clone, Copy)]
enum Route {
    File(&'static str),
    Voice,
    GameType,
}

struct Kind {
    id: &'static str,
    name: &'static str,
    input: &'static str,
    icon: Icon,
    group: &'static str,
    routes: &'static [Route],
}

use Route::File;

const ART: &str = "Art and sound";
const GAME: &str = "Game";
static KINDS: [Kind; 7] = [
    Kind { id: "picture", name: "Picture", input: "Blank, PNG, words or references", icon: Icon::Picture, group: ART, routes: &[] },
    Kind { id: "sound", name: "Sound", input: "Tracks, a 16-bit WAV or code", icon: Icon::Sound, group: ART, routes: &[File("new-sound"), File("new-sound-file"), File("new-code")] },
    Kind { id: "voice", name: "Voice line", input: "A prepared voice and a line", icon: Icon::Mic, group: ART, routes: &[Route::Voice] },
    Kind { id: "model", name: "Model", input: "model.yaml and its PNG atlas", icon: Icon::Crate, group: ART, routes: &[File("new-model-file")] },
    Kind { id: "level", name: "Level", input: "A name and a starter or mesh", icon: Icon::Level, group: GAME, routes: &[File("new-map"), File("import-mesh")] },
    Kind { id: "tag", name: "Tag", input: "A type, a path and a package", icon: Icon::Label, group: GAME, routes: &[File("new-tag"), File("new-effect")] },
    Kind { id: "game-type", name: "Game type", input: "A name and a rules script or starter", icon: Icon::Rules, group: GAME, routes: &[Route::GameType] },
];

/// The search matches the kind's name and what it takes as input.
fn matching(find: &str) -> Vec<&'static Kind> {
    let query = find.to_lowercase();
    KINDS.iter().filter(|kind| {
        let extra = match kind.id {
            "picture" => "file JPG TGA PSD DDS",
            "sound" => "16-bit PCM",
            "voice" => "text",
            _ => "",
        };
        let terms = format!("{} {} {extra}", kind.name, kind.input).to_lowercase();
        query.split_whitespace().all(|word| terms.contains(word))
    }).collect()
}

#[derive(Default)]
pub(super) struct Routes {
    kind: Option<&'static Kind>,
    find: String,
    folded: BTreeSet<&'static str>,
    finding: bool,
    find_pick: Option<&'static str>,
    new_game_type: game_type::New,
}

impl Routes {
    /// Kind selection only changes the view. A command requires its own press.
    pub(super) fn list(&mut self, cx: &mut Cx<'_, '_>) -> Option<Start> {
        let ui = cx.ui;
        let mut layout = Dock::new(ui, Area::here(ui, cx.room));
        let (changed, typing) = layout.top(size::SEARCH, |bar| {
            Search::new("maker-kind-search", "Find a kind", bar.width()).show(ui, &mut self.find, &mut false)
        }).unwrap_or_default();
        let was_typing = std::mem::replace(&mut self.finding, typing);
        let shown = matching(&self.find);
        if changed {
            self.find_pick = shown.first().map(|kind| kind.id);
            for kind in &shown {
                self.folded.remove(kind.group);
            }
        }
        let mut chose = None;
        if cx.focused && (typing || was_typing) && free_keys(ui) {
            let at = shown.iter().position(|kind| Some(kind.id) == self.find_pick);
            if typing && let Some(n) = interact::result_step(ui, at, shown.len(), shown.len()) {
                self.find_pick = Some(shown[n].id);
            }
            if [Key::Enter, Key::KeypadEnter].into_iter().any(|key| ui.is_key_pressed_with_repeat(key, false)) {
                chose = shown.iter().copied().find(|kind| Some(kind.id) == self.find_pick)
                    .or_else(|| shown.first().copied());
            }
        }

        let picked = match cx.app.maker.ui.route {
            MakerRoute::Other => self.kind.map_or("picture", |kind| kind.id),
            _ => "picture",
        };
        layout.rest().scroll(ui, "##maker-kinds", |column| column.put(|width| {
            if shown.is_empty() {
                words::note(ui, "No kinds match this search.", None);
            }
            let mut group = "";
            let mut open = true;
            for kind in shown {
                if kind.group != group {
                    group = kind.group;
                    open = band(ui, &mut self.folded, kind.group, kind.group, "");
                }
                if !open {
                    continue;
                }
                let selected = if typing && self.find_pick.is_some() {
                    self.find_pick == Some(kind.id)
                } else {
                    picked == kind.id
                };
                let card = Card {
                    id: &format!("maker-kind-{}", kind.id),
                    tip: Tip::new(kind.name, "Shows the starting points for this kind").note(kind.input).key(Bound::Focused("Return")),
                    note: kind.input,
                    picture: None,
                    icon: kind.icon,
                    selected,
                    off: None,
                };
                let hit = card.choice(ui, width);
                if hit.clicked || hit.return_pressed(ui) {
                    chose = Some(kind);
                }
            }
            recent(cx, &mut self.folded, width);
        }));

        chose.map(|kind| {
            self.kind = Some(kind);
            if kind.routes.is_empty() { Start::Picture } else { Start::Other }
        })
    }

    /// The kind's real commands, or the existing form where it has no File command.
    pub(super) fn choices(&mut self, cx: &mut Cx<'_, '_>) {
        let Some(kind) = self.kind.filter(|kind| !kind.routes.is_empty()) else { return };
        let ui = cx.ui;
        let mut pressed = None;
        Area::here(ui, cx.room).scroll(ui, "##maker-choices", |column| column.put(|width| {
            start::section_note(ui, kind.name, "", width);
            for &route in kind.routes {
                let (id, name, icon, does, off) = match route {
                    File(id) => {
                        let d = catalogue::get(id);
                        (id, d.label, d.icon.unwrap_or(kind.icon), d.explain, catalogue::off(cx.app, d))
                    }
                    Route::Voice => (
                        "voice-line", "Open Voice", Icon::Mic,
                        "Opens the Voice editor to choose a voice and type the line", None,
                    ),
                    Route::GameType => (
                        "game-type", "New game type script…", Icon::Rules,
                        "Choose a blank script or start from an existing game type", None,
                    ),
                };
                let hit = Row::new(&format!("maker-route-{id}"), name)
                    .list().icon(icon).does(does).off(off.as_deref()).show(ui);
                focus::row(ui);
                if off.is_none() && (hit.clicked || hit.opened) {
                    pressed = Some(route);
                }
            }
        }));
        match pressed {
            Some(File(id)) => {
                cx.studio.run_command(ui, cx.app, id, cx.actions);
                if id == "new-code" {
                    // This File command opens Make itself, on the shared code form.
                    self.kind = None;
                    cx.app.maker.ui.makes = crate::app::new_asset::Made::Sound;
                    cx.app.maker.ui.tag.clear();
                    cx.app.maker.ui.check.clear();
                }
            }
            Some(Route::Voice) => {
                let voice = cx.app.voices.doc.clone().unwrap_or_else(|| ANNOUNCER.to_owned());
                cx.app.open_voice(&voice);
            }
            Some(Route::GameType) => self.new_game_type.open(),
            None => {}
        }
        self.new_game_type.show(cx);
    }
}

fn free_keys(ui: &Ui) -> bool {
    let io = ui.io();
    !io.key_alt() && !io.key_ctrl() && !io.key_super() && !io.key_shift()
        && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP)
}

/// The same still-open documents the command pane offers as recent.
fn recent_docs(app: &App) -> impl Iterator<Item = Doc> + '_ {
    let mut seen = HashSet::new();
    app.doc_trail().0.iter().rev().copied()
        .filter(move |doc| seen.insert(*doc) && app.tabs().iter().any(|tab| tab.doc == *doc))
}

fn recent(cx: &mut Cx<'_, '_>, folded: &mut BTreeSet<&'static str>, width: f32) {
    let ui = cx.ui;
    let mut docs = recent_docs(cx.app).peekable();
    if docs.peek().is_none() || !band(ui, folded, "maker-recent", "Recent", "") {
        return;
    }
    for doc in docs {
        let icon = match doc {
            Doc::Map => Icon::Level,
            Doc::Sound(_) => Icon::Sound,
            Doc::Voice => Icon::Mic,
            Doc::Rules => Icon::Rules,
            Doc::Material(_) => Icon::Material,
            Doc::SourceAsset(_) if cx.app.own_picture(doc).is_some() => Icon::Picture,
            Doc::SourceAsset(_) => Icon::Crate,
            Doc::Package => Icon::Package,
            Doc::Tag(id) => cx.app.tags.tag(id).map_or(Icon::Label, |tag| crate::ui::tags::class::icon(tag.group)),
            _ => Icon::Clock,
        };
        let title = cx.app.doc_title(doc);
        let package = cx.app.own_picture(doc).map(|p| p.package);
        let note = package.as_deref().map_or_else(String::new, |id| {
            cx.app.local_packages().into_iter().find(|(key, _)| key == id)
                .map_or_else(|| crate::app::patch_store::package_label(id).to_owned(), |(_, name)| name)
        });
        let preview = (doc == Doc::Map).then(|| cx.app.loaded_map()).flatten().and_then(|map| {
            let pic = cx.app.halo2_card(map)?.picture.clone()?;
            let tex = cx.studio.map_list.picture(cx.gpu, &format!("maker-recent-map-{map}"), &pic)?;
            Some((tex, [pic.width, pic.height]))
        });
        let card = Card {
            id: &format!("maker-recent-{doc:?}"),
            tip: Tip::new(&title, "Returns to this open document").note(&note).key(Bound::Focused("Return")),
            note: &note,
            picture: preview.map(|p| p.0),
            icon,
            off: None,
            selected: false,
        };
        let hit = card.drawn(ui, width, size::VALUE_ROW_NUMBER, |centre, room| {
            let min = [0, 1].map(|i| (centre[i] - room[i] * 0.5).round());
            let max = [0, 1].map(|i| min[i] + room[i]);
            picture::preview(ui, &crate::theme::paint(), min, max, preview, icon);
        });
        if hit.clicked || hit.return_pressed(ui) {
            cx.actions.push(Action::FocusDoc(doc));
        }
    }
}

#[cfg(test)]
mod tests;
