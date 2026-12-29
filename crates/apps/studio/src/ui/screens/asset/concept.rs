//! The Concept page: what the person wants in words and pictures, the tries
//! made from them side by side, the one that is picked, and the same thing
//! from each side with its real size.

use std::path::PathBuf;

use asset_flow::{Kind, Try, Way as Made};
use dear_imgui_rs::Key;
use map::FourCC;

use super::things::Things;
use super::{Way, act, edit, nothing, sheet, ways};
use crate::app::App;
use crate::app::asset_docs::{AssetAction, JobSort, LIKES, TRIES, group_of, tag_of};
use crate::app::file_pictures::Seen;
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::feedback;
use crate::ui::kit::field;
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tile::Small;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::words;
use crate::ui::screens::picture::sign_in;
use crate::ui::screens::usage;
use crate::ui::shell::Cx;

/// How tall the strip of the tries is, and what is asked for in.
const STRIP: f32 = 96.0;
const WORDS: f32 = 128.0;
const ADD: &str = "##asset-like-add";
const LIST: &str = "##asset-like-list";

#[derive(Default)]
pub(super) struct Concept {
    things: Things,
    sheet: sheet::SheetPage,
}

/// A picture file the person picks.
pub(super) fn picture_file(cx: &Cx<'_, '_>, title: &str) -> Option<PathBuf> {
    cx.studio.dialogs.then(|| FileDialog::new().set_title(title).add_filter("Picture", &["png", "jpg", "jpeg", "tga", "bmp"]).pick_file()).flatten()
}

/// A room of the picture's own shape in `area`.
pub(super) fn fitted(area: Area, [w, h]: [u32; 2]) -> Area {
    let by = (area.width() / w.max(1) as f32).min(area.height() / h.max(1) as f32);
    area.stick(Stick::Centre, [w as f32 * by, h as f32 * by])
}

/// Shows the four views of the asset's tab `id`, or its main picture.
fn shows_sheet(app: &mut App, id: u64, shown: bool) {
    if let Ok(open) = app.asset_docs.get_mut(id) {
        open.sheet_shown = shown;
    }
}

impl Concept {
    pub(super) fn document(&mut self, cx: &mut Cx<'_, '_>, id: u64, area: Area) {
        let ui = cx.ui;
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        let asset = open.asset().clone();
        let looks_at = open.looks_at;
        let on_sheet = open.sheet_shown && asset.concept.sheet.is_some();
        let asked: Vec<_> = open.asked.iter().map(|a| a.sort).collect();
        let mut dock = Dock::new(ui, area);
        let way = asset.concept.way;
        match ways(ui, &mut dock, [
            Way { id: "asset-own-picture", name: "Use mine instead", note: "A picture or drawing you have", does: "Brings in a picture and uses it", icon: Icon::Download, on: way == Made::Import, off: None },
            Way { id: "asset-draw", name: "Draw it here", note: "Opens a blank page in Picture", does: "Paint it, save it, then bring it in here", icon: Icon::Paint, on: way == Made::Build, off: None },
            Way { id: "asset-ai-picture", name: "Make it with AI", note: "From your words and pictures", does: "Say what you want at the right", icon: Icon::Star, on: matches!(way, Made::Ai | Made::None), off: None },
        ]) {
            Some(0) => {
                if let Some(path) = picture_file(cx, "Use a picture") {
                    act(cx, AssetAction::OwnPicture { id, path });
                }
            }
            Some(1) => act(cx, AssetAction::DrawConcept(id)),
            Some(_) => edit(cx, id, "Make it with AI", None, |a| a.concept.way = Made::Ai),
            None => {}
        }
        if asset.concept.sheet.is_some() {
            dock.top(size::PANE_TOOLS, |area| area.pad(Pad::sides(space::EDGE, 0.0)).draw(ui, |_| {
                if let Some(at) = crate::ui::kit::tabs::segmented_tips(ui, &["Main picture", "Front, side, back and top"], &["Shows the picture the asset is made from", "Shows the same thing from four sides, for the model"], "asset-concept-shows", usize::from(on_sheet)) {
                    shows_sheet(cx.app, id, at == 1);
                }
            }));
        }
        if on_sheet {
            return dock.fill(|area| self.sheet.document(cx, id, area)).unwrap_or_default();
        }
        let waits = asked.iter().filter(|s| **s == JobSort::Try).count();
        if !asset.concept.tries.is_empty() || waits > 0 {
            dock.bottom(STRIP + 2.0 * space::EDGE, |area| self.strip(cx, id, &asset.concept.tries, asset.concept.picked, looks_at, waits, area.pad(Pad::all(space::EDGE))));
            Self::keys(cx, id, asset.concept.tries.len(), looks_at);
        }
        dock.fill(|area| {
            let shown = asset.concept.tries.get(looks_at).map(|t| (t, cx.app.asset_picture_seen(id, &t.picture)));
            match shown {
                Some((t, Seen::Is(picture))) => fitted(area, [picture.width, picture.height]).draw(ui, |area| {
                    let texture = cx.studio.map_list.picture(cx.gpu, &format!("asset-{id}-main"), &picture);
                    let stage = Stage { id: "asset-concept", tip: Tip::new("The picture", if t.words.is_empty() { "Yours" } else { t.words.as_str() }), picture: texture, icon: Icon::Picture, words: "", busy: false };
                    stage.show_as(ui, area.size(), &[], None);
                }).unwrap_or_default(),
                Some((_, Seen::Reading)) => super::reads(ui, area),
                None if asset.concept.tries.is_empty() => nothing(ui, area, Icon::Picture, "No picture yet", "Say what you want at the right and press Make, or bring in one of yours"),
                _ => nothing(ui, area, Icon::Picture, "This picture does not read", "Make it again, or bring in another"),
            }
            if !asked.is_empty() {
                let words = if asked.contains(&JobSort::Sheet) { "Drawing it from each side".to_owned() } else { format!("Making {waits} pictures") };
                let ([x, y], _) = area.corners();
                let stop = Button::new("asset-stop-pictures", "Stop", "Stops the pictures that are being made");
                if feedback::picture_job(ui, [x, y, area.width(), area.height()], &words, stop) {
                    act(cx, AssetAction::StopPictures(id));
                }
            }
        });
    }

    fn keys(cx: &mut Cx<'_, '_>, id: u64, count: usize, at: usize) {
        let ui = cx.ui;
        if !cx.focused || count == 0 || crate::ui::interact::text_active(ui) || ui.io().key_super() || ui.io().key_ctrl() {
            return;
        }
        let to = if ui.is_key_pressed(Key::LeftArrow) { at.checked_sub(1) } else if ui.is_key_pressed(Key::RightArrow) { Some(at + 1).filter(|n| *n < count) } else { None };
        if let Some(to) = to && let Ok(open) = cx.app.asset_docs.get_mut(id) {
            open.looks_at = to;
        }
        if ui.is_key_pressed(Key::Enter) {
            use_it(cx, id, at);
        }
    }

    /// The tries, side by side, and what is done with the one looked at.
    #[allow(clippy::too_many_arguments)]
    fn strip(&mut self, cx: &mut Cx<'_, '_>, id: u64, tries: &[Try], picked: Option<usize>, at: usize, waits: usize, area: Area) {
        let ui = cx.ui;
        let mut dock = Dock::new(ui, area);
        let off = cx.app.asset_pictures_off();
        dock.right(Len::Is(size::DIALOG_REPORT / 5.0), |area| layout::column(ui, |column| {
            column.gap(space::EDGE);
            let none = tries.is_empty().then_some("There is no picture yet");
            let is = picked == Some(at);
            let words = if is { "This is the one" } else { "Use this one" };
            let button = Button::new("asset-use", words, "Goes on from this picture").width(area.width()).key(Bound::Own("Return"));
            if column.put(|_| button.tone(Tone::Primary).off(none.or(is.then_some("It is picked already"))).show(ui)) {
                use_it(cx, id, at);
            }
            if column.put(|_| Button::new("asset-more-like", "More like this", "Makes four more, close to this one").width(area.width()).off(none.or(off.as_deref())).show(ui)) {
                act(cx, AssetAction::Pictures { id, count: TRIES, like: Some(at) });
            }
        }));
        dock.fill(|area| area.scroll_across(ui, "##asset-tries", || {
            let wide = (area.height() * 1.6).round();
            let waiting = (waits > 0).then(|| if waits == 1 { "1 more is being made".to_owned() } else { format!("{waits} more are being made") });
            let mut cells = vec![Len::Is(wide); tries.len()];
            cells.extend(waiting.as_ref().map(|words| Len::Is(ui.calc_text_size(words)[0].ceil() + 1.0)));
            let across: f32 = cells.iter().map(|cell| if let Len::Is(wide) = cell { wide + space::EDGE } else { 0.0 }).sum();
            layout::across(ui, [across, area.height()], &cells, space::EDGE, |n, _| {
                let Some(one) = tries.get(n) else {
                    words::muted(ui, waiting.as_deref().unwrap_or_default());
                    return;
                };
                let picture = cx.app.asset_picture(id, &one.picture);
                let texture = picture.as_ref().and_then(|p| cx.studio.map_list.picture(cx.gpu, &format!("asset-{id}-{}", one.picture), p));
                let tile = format!("asset-try-{n}");
                let does = match (picked == Some(n), one.words.is_empty()) {
                    (true, _) => "The one that is picked",
                    (_, true) => "One of yours",
                    _ => one.words.as_str(),
                };
                let name = format!("Picture {}", n + 1);
                let small = Small { id: &tile, tip: Tip::new(&name, does), picture: texture, size: picture.map_or([16, 10], |p| [p.width, p.height]), on: n == at };
                if small.show_in(ui, [wide, area.height()]).clicked && let Ok(open) = cx.app.asset_docs.get_mut(id) {
                    open.looks_at = n;
                }
            });
        }));
    }

    pub(super) fn side(&mut self, cx: &mut Cx<'_, '_>, id: u64) {
        let ui = cx.ui;
        let Ok(open) = cx.app.asset_docs.get(id) else { return };
        let asset = open.asset().clone();
        layout::column(ui, |column| column.inset(Pad::all(space::EDGE), |column| {
            column.gap(space::EDGE);
            column.put(|_| words::bold_text(ui, &cx.studio.fonts(), "What do you want?"));
            let mut typed = asset.concept.words.clone();
            let hint = match asset.kind {
                Kind::Vehicle => "An old farm truck. Wooden sides on the back, big mud tyres, a rounded nose and three lamps on the roof.",
                Kind::Weapon => "A hunting rifle with a long barrel, a wooden stock and a scope.",
                Kind::Skybox => "Evening over far hills, thin cloud and the ring rising at the left.",
            };
            let tip = Tip::new("What do you want?", "What it is, its shape, what it is made of and its colours");
            if column.put(|w| field::area_hint(ui, "asset-words", tip, &mut typed, [w, WORDS], hint)) {
                edit(cx, id, "What it is", Some("words"), |a| a.concept.words = typed);
            }
            column.put(|_| words::bold_text(ui, &cx.studio.fonts(), "Go by these pictures"));
            column.put(|w| self.likes(cx, id, &asset.concept.like, w));
            if let Some(why) = column.put(|w| sign_in(cx, w)) {
                column.put(|w| words::paragraph(ui, &why, t::DIM, w));
            }
            let none = asset.concept.words.trim().is_empty().then(|| "Say what you want first".to_owned());
            let off = none.or_else(|| cx.app.asset_pictures_off());
            let again = !asset.concept.tries.is_empty();
            let make = Button::new("asset-make-pictures", if again { "Make again" } else { "Make" }, "Makes four pictures to choose from. Sends your words and these pictures");
            let first = asset.picture().is_none();
            let (maker, each) = (cx.app.imagegen.source_name(), cx.app.imagegen.picture_cost());
            column.put(|w| usage::of_make(cx, maker, TRIES, each, w));
            if column.put(|w| make.tone(if first { Tone::Primary } else { Tone::Plain }).width(w).off(off.as_deref()).show(ui)) {
                act(cx, AssetAction::Pictures { id, count: TRIES, like: None });
            }
            let by = if cx.app.imagegen.source_name() == "codex" { "Made by Codex" } else { "Made by the picture maker chosen in Settings" };
            column.put(|_| words::muted(ui, by));
        }));
        if asset.kind != Kind::Skybox {
            let mut open = true;
            band(ui, "asset-sheet", "Front, side, back and top", "", &mut open);
            if self.sheet.side(cx, id, &asset) {
                shows_sheet(cx.app, id, true);
            }
        }
    }

    /// The pictures it goes by: each comes out when it is pressed.
    fn likes(&mut self, cx: &mut Cx<'_, '_>, id: u64, likes: &[String], width: f32) {
        let ui = cx.ui;
        let mut out = None;
        let many = likes.len() + 1;
        layout::tiles(ui, width, [size::START_CHOICES / 5.0, size::form_row() * 2.0], space::EDGE, many, |n, area| {
            let Some(like) = likes.get(n) else {
                let off = (likes.len() >= LIKES).then_some("It goes by enough pictures: take one out first");
                if Button::new("asset-like", "Add", "Picks something of the game, or a picture of yours. Pressing Make sends it").icon(Icon::Add).width(area.width()).off(off).show(ui) {
                    menu::open_below(ui, ADD, false);
                }
                return;
            };
            let name = super::steps::leaf(like);
            let picture = match tag_of(like) {
                Some(key) => cx.app.asset_tag_picture(&key).ok(),
                None => cx.app.asset_picture(id, like),
            };
            let texture = picture.as_ref().and_then(|p| cx.studio.map_list.picture(cx.gpu, &format!("asset-like-{like}"), p));
            let tile = format!("asset-like-{n}");
            let small = Small { id: &tile, tip: Tip::new(&name, "Press to take it out"), picture: texture, size: picture.map_or([16, 10], |p| [p.width, p.height]), on: false };
            if small.show_in(ui, area.size()).clicked {
                out = Some(n);
            }
        });
        if let Some(n) = out {
            edit(cx, id, "Picture taken out", None, |a| drop(a.concept.like.remove(n)));
        }
        let mut list = false;
        if let Some(_menu) = menu::popup(ui, ADD) {
            list = MenuRow::new("asset-like-game", "One in the game...").icon(Icon::Vehicle).does("A vehicle, a weapon or an object, drawn from your disc").show(ui);
            if MenuRow::new("asset-like-own", "A picture of yours...").icon(Icon::FolderOpen).does("Copies it into the package").show(ui)
                && let Some(path) = picture_file(cx, "Go by a picture")
            {
                act(cx, AssetAction::LikeFile { id, path });
            }
        }
        if list {
            let first = cx.app.asset_docs.get(id).map_or(FourCC(*b"vehi"), |o| group_of(o.asset().kind));
            let mut groups = vec![FourCC(*b"vehi"), FourCC(*b"weap"), FourCC(*b"scen")];
            groups.sort_by_key(|g| *g != first);
            self.things.open(ui, cx.app, LIST, &groups);
        }
        if let Some(like) = self.things.show(ui, LIST) {
            act(cx, AssetAction::Like { id, like });
        }
    }
}

fn use_it(cx: &mut Cx<'_, '_>, id: u64, at: usize) {
    edit(cx, id, "Pick a picture", None, |a| {
        if at < a.concept.tries.len() {
            a.concept.picked = Some(at);
        }
    });
}
