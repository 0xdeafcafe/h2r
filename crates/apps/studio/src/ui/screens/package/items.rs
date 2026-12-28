//! What is in a package, as pictures by kind: one card an item. A press
//! opens it where it is edited; the right button has the rest.

mod listing;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use dear_imgui_rs::{Key, MouseButton, TextureId};
use serde_json::{Value, json};

use super::command;
use super::kinds::{GROUPS, is};
use crate::app::{Action, App};
use crate::app::map_cards::package_picture;
use crate::app::map_pack::Picture;
use crate::app::package_doc::method as m;
use crate::ui::kit::card::{CARD, Card, Shot, ShotSize, Shown};
use crate::ui::kit::feedback;
use crate::ui::kit::form;
use crate::ui::kit::game_art::GameArt;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Pad};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::selection::{self, Drag, Follow, Mode};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::screens::changes::parts::shelf;
use crate::ui::shell::Cx;

const GAP: f32 = space::WORD;
/// Before the key of an uploaded picture.
const PICTURES: &str = "package:";

/// `edits/kit.weap.yaml` as `kit`.
fn stem(path: &str) -> &str {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    file.split('.').next().filter(|s| !s.is_empty()).unwrap_or(file)
}

/// What an item is called: its tag's last part, else its file's.
pub(super) fn name(item: &Value) -> String {
    let words = |k: &str| item[k].as_str().filter(|s| !s.is_empty());
    words("tag").or_else(|| words("source")).or_else(|| item["inputs"][0].as_str()).map_or_else(
        || is(item["kind"].as_str().unwrap_or_default()).words.to_owned(),
        |path| stem(path).replace('_', " "),
    )
}

/// The levels an item is for, in words.
pub(super) fn levels(maps: &Value) -> String {
    match (maps.as_str(), maps.as_array()) {
        (Some("all") | None, None) => "every level".to_owned(),
        (Some(class), _) => format!("{} levels", class.replace('-', " ")),
        (None, Some(names)) => match names.len() {
            1 => names[0].as_str().unwrap_or_default().to_owned(),
            n => format!("{n} levels"),
        },
    }
}

/// The items `find` leaves, by group in the page's order.
pub(super) fn grouped<'a>(items: &'a [Value], find: &str) -> Vec<(&'static str, Vec<(usize, &'a Value)>)> {
    let find = find.trim().to_lowercase();
    let mut out: BTreeMap<usize, Vec<(usize, &Value)>> = BTreeMap::new();
    for (n, item) in items.iter().enumerate() {
        let kind = is(item["kind"].as_str().unwrap_or_default());
        let said = |k: &str| item[k].as_str().unwrap_or_default().to_lowercase();
        let hit = find.is_empty()
            || [said("tag"), said("source"), kind.words.to_lowercase(), kind.group.to_lowercase(), name(item).to_lowercase()]
                .iter()
                .any(|s| s.contains(&find));
        if hit {
            let at = GROUPS.iter().position(|g| *g == kind.group).unwrap_or(GROUPS.len());
            out.entry(at).or_default().push((n, item));
        }
    }
    out.into_iter().map(|(g, rows)| (GROUPS[g], rows)).collect()
}

/// The level an item opens in: the open one when the item is for it, else
/// the first of its own that is here.
fn opens_in(app: &App, item: &Value) -> Option<String> {
    let names: Vec<&str> = item["maps"].as_array()?.iter().filter_map(Value::as_str).collect();
    if let Some(open) = app.loaded_map()
        && names.iter().any(|n| n.eq_ignore_ascii_case(open))
    {
        return Some(open.to_owned());
    }
    #[cfg(feature = "native")]
    let first = {
        let pack = app.mappack_maps();
        names.iter().find(|n| app.maps().iter().chain(&pack).any(|map| map.eq_ignore_ascii_case(n)))
    };
    // The page opens no level by itself: it says which one to open.
    #[cfg(not(feature = "native"))]
    let first = names.first();
    first.map(|n| (*n).to_owned())
}

/// The picture the game lists level `map` by.
#[cfg(feature = "native")]
fn level_card(app: &App, map: &str) -> Option<Arc<Picture>> {
    app.halo2_card(map)?.picture.clone()
}

/// The browser does not read the main menu's pictures.
#[cfg(not(feature = "native"))]
fn level_card(_app: &App, _map: &str) -> Option<Arc<Picture>> {
    None
}

/// The file of an item that is a picture.
fn picture_file(item: &Value) -> Option<&str> {
    let inputs = item["inputs"].as_array().into_iter().flatten().filter_map(Value::as_str);
    item["source"].as_str().into_iter().chain(inputs).find(|f| {
        let f = f.to_ascii_lowercase();
        [".png", ".jpg", ".jpeg"].iter().any(|x| f.ends_with(x))
    })
}

/// The pictures of the package in front, read a file a frame.
#[derive(Default)]
pub(super) struct Pictures {
    of: (String, u64),
    read: HashMap<String, Option<Arc<Picture>>>,
    /// One was read this frame.
    busy: bool,
}

impl Pictures {
    /// Before the page is drawn: another package, or this one written to,
    /// has other pictures.
    pub(super) fn turn(&mut self, cx: &mut Cx<'_, '_>, id: &str) {
        let of = (id.to_owned(), cx.app.package_document.revision);
        if self.of != of {
            cx.studio.map_list.forget(cx.gpu, PICTURES);
            *self = Self { of, ..Self::default() };
        }
        self.busy = false;
    }

    /// The picture `file` of the package's folder `dir`.
    pub(super) fn file(&mut self, cx: &mut Cx<'_, '_>, dir: &str, file: &str) -> Option<(TextureId, [u32; 2])> {
        if !self.read.contains_key(file) {
            if self.busy {
                crate::perf::keep_drawing("package pictures");
                return None;
            }
            self.busy = true;
            self.read.insert(file.to_owned(), package_picture(Path::new(dir), file));
        }
        let picture = self.read.get(file)?.clone()?;
        let size = [picture.width, picture.height];
        cx.studio.map_list.picture(cx.gpu, &format!("{PICTURES}{file}"), &picture).map(|p| (p, size))
    }

    /// The picture of `item`: its own file, or the level it is for.
    fn item(&mut self, cx: &mut Cx<'_, '_>, dir: Option<&str>, item: &Value) -> Option<Shown> {
        if let (Some(dir), Some(file)) = (dir, picture_file(item)) {
            return self.file(cx, dir, file);
        }
        if is(item["kind"].as_str()?).group != GROUPS[0] {
            return None;
        }
        let [map] = item["maps"].as_array()?.as_slice() else { return None };
        let map = map.as_str()?;
        let picture = level_card(cx.app, map)?;
        cx.studio.map_list.picture(cx.gpu, &format!("{PICTURES}level:{map}"), &picture)
            .map(|texture| (texture, [picture.width, picture.height]))
    }
}

/// What the page keeps of its cards.
#[derive(Default)]
pub(super) struct Cards {
    pub(super) find: String,
    pub(super) pictures: Pictures,
    listing: listing::Listing,
    shut: BTreeSet<&'static str>,
    picked: BTreeSet<usize>,
    sweep: Option<Drag<BTreeSet<usize>>>,
    document: (String, u64),
}

impl Cards {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, read: &Value) {
        let ui = cx.ui;
        let document = (read["id"].as_str().unwrap_or_default().to_owned(), cx.app.package_document.revision);
        if self.document != document {
            self.document = document;
            self.picked.clear();
            self.sweep = None;
        }
        let items = read["items"].as_array().map_or(&[][..], Vec::as_slice);
        let w = ui.content_region_avail()[0];
        let area = [w, 8.0 * size::ROW];
        if items.is_empty() {
            self.sweep = None;
            let hint = "What you save while Studio works on this package goes in it";
            feedback::empty(ui, "package-nothing", Icon::Package, "There is nothing in it yet", hint, None, area);
            return;
        }
        let mut groups = grouped(items, &self.find);
        let sharing = cx.app.changes_page.view == super::View::Sharing;
        if sharing {
            let rows = groups.into_iter()
                .filter(|(kind, _)| self.listing.group.is_none_or(|group| *kind == group))
                .flat_map(|(_, rows)| rows)
                .collect();
            groups = vec![("", rows)];
        }
        if groups.is_empty() {
            self.sweep = None;
            feedback::empty(ui, "package-none", Icon::Search, "Nothing in it by that name", "Try its kind, or the tag it changes", None, area);
            return;
        }
        let (origin, _) = Area::here(ui, [w, 0.0]).corners();
        let view = selection::window(ui);
        let mut sweep = self.sweep.take().map(|mut drag| {
            let state = drag.follow(ui);
            (drag, state)
        });
        let swept = matches!(&sweep, Some((_, Follow::Box { .. } | Follow::Cancelled)));
        let marked = match &sweep {
            Some((drag, Follow::Box { point, done })) => {
                if !done {
                    selection::scroll(ui, *point, view);
                }
                let from = [origin[0] + drag.from[0], origin[1] + drag.from[1]];
                Some(selection::bounds(from, selection::clamp(*point, view)))
            }
            _ => None,
        };
        let mut hits = Vec::new();
        for (group, rows) in groups {
            let mut open = sharing || !self.shut.contains(group);
            if !sharing {
                form::band(ui, &format!("package-{group}"), group, &rows.len().to_string(), &mut open);
            }
            if open {
                self.shut.remove(group);
                let (start, _) = Area::here(ui, [w, 0.0]).corners();
                let before = (sweep.is_none() && ui.is_mouse_clicked(MouseButton::Left)).then(|| self.picked.clone());
                layout::column_wide(ui, w, |column| column.inset(Pad::all(GAP), |column| {
                    column.put(|width| {
                        let draw = |n: usize, tile: Area| {
                            let (a, b) = tile.corners();
                            let (index, item) = rows[n];
                            if marked.is_some_and(|rect| selection::overlaps(rect, [a, b])) {
                                hits.push(index);
                            }
                            self.card(cx, read, index, item, swept, sharing.then_some(tile.width()));
                        };
                        if sharing {
                            shelf(ui, width, rows.len(), draw);
                        } else {
                            layout::flow(ui, width, [GAP; 2], &vec![CARD; rows.len()], draw);
                        }
                    });
                }));
                let (_, foot) = Area::here(ui, [w, 0.0]).corners();
                if let Some(before) = before.filter(|_| selection::pressed(ui, [start, foot])) {
                    let [mx, my] = ui.io().mouse_pos();
                    let drag = Drag::new(ui, [mx - origin[0], my - origin[1]], before);
                    sweep = Some((drag, Follow::Waiting));
                }
            } else {
                self.shut.insert(group);
            }
        }
        if let Some((drag, state)) = sweep {
            match state {
                Follow::Waiting => self.sweep = Some(drag),
                Follow::Click => {}
                Follow::Cancelled => self.picked = drag.before,
                Follow::Box { done, .. } => {
                    self.picked = drag.mode.apply(&drag.before, hits);
                    if !done {
                        self.sweep = Some(drag);
                        if let Some(rect) = marked {
                            selection::paint(view, rect);
                        }
                    }
                }
            }
        }
        if cx.focused && crate::ui::interact::edit_escape(ui) {
            self.picked.clear();
        }
    }

    fn card(&mut self, cx: &mut Cx<'_, '_>, read: &Value, index: usize, item: &Value, swept: bool, shelf_width: Option<f32>) {
        let ui = cx.ui;
        let kind = is(item["kind"].as_str().unwrap_or_default());
        let asset = item["asset"].as_str().unwrap_or_default();
        let (id, name) = (format!("package-item-{index}"), name(item));
        let wrong = item["edits_error"].as_str();
        let mut does = match wrong.map(str::to_owned).or_else(|| changed(item)) {
            Some(lines) => format!("{}, on {}.\n{lines}", kind.words, levels(&item["maps"])),
            None => format!("{}, on {}.", kind.words, levels(&item["maps"])),
        };
        does.push_str("\nDrag a box to select several cards.");
        let note = if wrong.is_some() { "Can't be read" } else { kind.words };
        let path = item["tag"].as_str().or(item["source"].as_str()).unwrap_or_default();
        let revealed = cx.app.package_document.picked_item.as_deref() == Some(asset);
        let picked = self.picked.contains(&index) || revealed;
        let picture = self.pictures.item(cx, read["dir"].as_str(), item);
        let hud = wrong.is_none() && item["kind"] == "hud";
        let picture = picture.or_else(|| hud.then(|| GameArt::Hud.picture())?);
        let icon = if wrong.is_some() { Icon::Warning } else { kind.icon };
        let tip = Tip::new(&name, &does).note(path);
        let on = if let Some(width) = shelf_width {
            let tip = tip.key(Bound::Focused("Return"));
            Shot { id: &id, tip, note, picture, icon, off: None }.pick_as(ui, width, picked, "", ShotSize::Shelf)
        } else {
            Card { id: &id, tip, note, picture: picture.map(|(texture, _)| texture), icon, selected: picked, off: None }.show(ui)
        };
        if revealed && std::mem::take(&mut cx.app.package_document.reveal_item) {
            ui.set_scroll_here_y(0.5);
        }
        if on.clicked && !swept {
            let mode = Mode::at_press(ui);
            self.picked = mode.apply(&self.picked, [index]);
            if mode == Mode::Replace {
                open(cx, item);
            }
        }
        let local = read["editable"] == true;
        if local && on.key(ui, Key::Delete) {
            self.take_out(cx, read, index);
        }
        if let Some(_menu) = menu::context(ui, &id, &on) {
            if MenuRow::new("package-item-open", "Open").icon(Icon::Open).does("Opens it where it is edited").show(ui) {
                open(cx, item);
            }
            menu::rule(ui);
            let off = (!local).then_some("It comes with the game");
            let row = MenuRow::new("package-item-out", "Take out").icon(Icon::Remove).does("Takes it out of the package. Its file stays in the folder");
            if row.danger().off(off).show(ui) {
                self.take_out(cx, read, index);
            }
        }
    }

    fn take_out(&self, cx: &mut Cx<'_, '_>, read: &Value, index: usize) {
        if self.picked.contains(&index) {
            for &at in self.picked.iter().rev() {
                take_out(cx, read, at);
            }
        } else {
            take_out(cx, read, index);
        }
    }
}

/// The first few values an `edits` item changes.
pub(super) fn changed(item: &Value) -> Option<String> {
    const MOST: usize = 5;
    let mut lines = Vec::new();
    for edit in item["edits"].as_array()? {
        for set in edit["set"].as_array().into_iter().flatten() {
            lines.push(format!("{} = {}", set["path"].as_str().unwrap_or_default(), set["value"]));
        }
        for block in edit["block"].as_array().into_iter().flatten() {
            lines.push(format!("{} {}", block["op"].as_str().unwrap_or_default(), block["path"].as_str().unwrap_or_default()));
        }
    }
    let more = lines.len().saturating_sub(MOST);
    lines.truncate(MOST);
    if more > 0 {
        lines.push(format!("and {more} more"));
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

pub(super) fn open(cx: &mut Cx<'_, '_>, item: &Value) {
    if let Some(asset) = item["asset"].as_str() {
        cx.actions.push(Action::OpenAsset { asset: asset.to_owned(), map: opens_in(cx.app, item) });
    }
}

fn take_out(cx: &mut Cx<'_, '_>, read: &Value, index: usize) {
    command(cx, m::PACKAGE_ITEM_REMOVE, json!({"id": read["id"], "index": index}));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_a_package_holds_has_its_words() {
        // The manifest's kinds, by the word it writes for each.
        let text = include_str!("../../../../../../formats/content/src/package/manifest.rs");
        let body = text.split("pub enum Kind {").nth(1).unwrap().split("\n}").next().unwrap();
        let kinds: Vec<String> = body
            .lines()
            .map(str::trim)
            .filter(|l| !l.starts_with('/') && !l.is_empty())
            .map(|l| {
                let mut out = String::new();
                for c in l.trim_end_matches(',').chars() {
                    if c.is_uppercase() && !out.is_empty() {
                        out.push('-');
                    }
                    out.extend(c.to_lowercase());
                }
                out
            })
            .collect();
        assert!(kinds.len() > 30, "{kinds:?}");
        for kind in kinds {
            assert_ne!(is(&kind).icon, Icon::Help, "{kind} has no words on the package's page");
        }
    }

    #[test]
    fn items_stand_by_what_they_are_and_a_search_reads_their_words() {
        let items = [
            json!({"kind": "sound", "source": "sounds/door_open.sound.yaml", "maps": "all"}),
            json!({"kind": "edits", "source": "edits/kit.yaml", "tag": "weap:objects\\weapons\\battle_rifle", "maps": ["beta"]}),
            json!({"kind": "map-variant", "source": "maps/castle.h2mapvariant", "maps": ["midship"]}),
        ];
        let shown = |find: &str| -> Vec<(&str, Vec<String>)> {
            grouped(&items, find).into_iter().map(|(g, rows)| (g, rows.iter().map(|(_, i)| name(i)).collect())).collect()
        };
        assert_eq!(
            shown(""),
            [("Levels", vec!["castle".to_owned()]), ("Sounds", vec!["door open".into()]), ("Tags", vec!["battle rifle".into()])]
        );
        assert_eq!(shown("forge").len(), 1);
        assert_eq!(shown("RIFLE")[0].1, ["battle rifle"]);
        assert!(shown("banshee").is_empty());
        assert_eq!(levels(&items[0]["maps"]), "every level");
        assert_eq!(levels(&items[1]["maps"]), "beta");
        assert_eq!(levels(&json!("multiplayer")), "multiplayer levels");
    }

    #[cfg(feature = "native")]
    #[test]
    fn drag_across_package_cards_selects_them_together() {
        use crate::app::package_share::tests::{EDIT_ITEM, package};
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::play::testing::Temp;
        use crate::script::{Button, Step};

        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let data = Temp::new("package-card-box");
        let second = EDIT_ITEM.replace("kit.yaml", "second.yaml");
        package(&data.0, "", &format!("{EDIT_ITEM}{second}"));
        let edits = data.0.join("packages/mine/edits");
        std::fs::copy(edits.join("kit.yaml"), edits.join("second.yaml")).unwrap();
        let mut app = App::new();
        app.set_data_root(data.0.clone());
        app.dispatch(Action::OpenAsset { asset: "package:mine".into(), map: None });
        app.changes_page.view = super::super::View::Files;
        let frames = |h: &mut Headless, app: &mut App| {
            for _ in 0..3 {
                h.frame(app, 1.0 / 60.0).unwrap();
            }
        };
        frames(&mut h, &mut app);
        let card = |n| format!("screen-package>###package-item-{n}");
        let (first, _) = h.scene.find(&card(0)).unwrap();
        let (last, _) = h.scene.find(&card(1)).unwrap();
        let from = [first[0] - 2.0, first[1] + 3.0];
        let to = [last[2] - 2.0, last[3] - 3.0];
        for (point, down) in [(from, false), (from, true), (to, true), (to, false)] {
            h.mouse(point, down);
            frames(&mut h, &mut app);
        }
        h.step(&mut app, &Step::Click(card(1), Button::Right)).unwrap();
        frames(&mut h, &mut app);
        h.step(&mut app, &Step::Click("###menu-package-item-out".into(), Button::Left)).unwrap();
        frames(&mut h, &mut app);
        assert!(h.scene.find(&card(0)).is_err(), "both selected cards leave the package");
        assert!(edits.join("kit.yaml").is_file() && edits.join("second.yaml").is_file());
    }

    #[test]
    fn a_card_says_the_first_values_it_changes() {
        let set: Vec<Value> = (0..7).map(|n| json!({"path": format!("v{n}"), "value": n})).collect();
        let said = changed(&json!({"edits": [{"set": set}]})).unwrap();
        assert!(said.starts_with("v0 = 0\n") && said.ends_with("and 2 more"), "{said}");
        assert_eq!(changed(&json!({"kind": "sound"})), None);
    }
}
