//! What is in a package, as pictures by kind: one card an item. A press
//! opens it where it is edited; the right button has the rest.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Arc;

use dear_imgui_rs::{Key, TextureId};
use serde_json::{Value, json};
use studio_proto::method as m;

use super::command;
use crate::app::{Action, App};
use crate::app::map_cards::package_picture;
use crate::app::map_pack::Picture;
use crate::ui::kit::card::{CARD, Card};
use crate::ui::kit::feedback;
use crate::ui::kit::form;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::shell::Cx;

const GAP: f32 = space::WORD;
/// Before the key of an uploaded picture.
const PICTURES: &str = "package:";

/// What an item is: the group it is shown in, the words under its name and
/// the icon it has with no picture.
struct Is {
    group: &'static str,
    words: &'static str,
    icon: Icon,
}

/// The groups, in the page's order.
const GROUPS: [&str; 8] =
    ["Levels", "Models and animation", "Pictures and materials", "Sounds", "Tags", "Menus and HUD", "Game types", "Other"];

fn is(kind: &str) -> Is {
    let (group, words, icon) = match kind {
        "map" => (0, "Level", Icon::Level),
        "map-patch" => (0, "Changes to a level", Icon::Level),
        "map-variant" => (0, "Forge map", Icon::Level),
        "convert" => (0, "Converted level", Icon::Level),
        "level" => (0, "What is placed", Icon::Level),
        "plants" => (0, "Plants", Icon::Scenery),
        "creatures" => (0, "Creatures", Icon::Creature),
        "lightmap" => (0, "Baked light", Icon::Sun),
        "sky-light" => (0, "Light and air", Icon::Sun),
        "sky-preset" => (0, "Sky", Icon::Sky),
        "water" => (0, "Water", Icon::Water),
        "card" => (0, "Menu picture's camera", Icon::Camera),
        "cinematic" => (0, "Cinematic", Icon::Film),
        "model" => (1, "Model", Icon::Mesh),
        "animation" => (1, "Animation", Icon::Bone),
        "bitmap" => (2, "Picture", Icon::Picture),
        "bitmap-images" => (2, "Pictures", Icon::Picture),
        "material" => (2, "Material", Icon::Material),
        "material-look" => (2, "How materials look", Icon::Material),
        "sound" => (3, "Sound", Icon::Sound),
        "tag" => (4, "New tag", Icon::New),
        "edits" => (4, "Changed values", Icon::Settings),
        "tag-delta" => (4, "Changed tag", Icon::Settings),
        "sandbox" => (4, "Which tags a game uses", Icon::List),
        "screens" => (5, "Menu screen", Icon::Layers),
        "screen-edits" => (5, "Changes to a menu", Icon::Layers),
        "skin" => (5, "How a list looks", Icon::List),
        "settings" => (5, "Settings page", Icon::Settings),
        "hud" => (5, "HUD", Icon::Target),
        "strings" => (5, "Words", Icon::Text),
        "primitives" => (5, "Menu part", Icon::Layers),
        "rules" => (6, "Game type script", Icon::Rules),
        "variant" => (6, "Game variant", Icon::Rules),
        "playlist" => (6, "Playlist", Icon::Playlist),
        "vr-grip" => (7, "How a weapon is held in VR", Icon::Headset),
        "vr-tuning" => (7, "VR numbers", Icon::Headset),
        "kit" => (7, "Kit", Icon::Package),
        "data" => (7, "File", Icon::Bytes),
        _ => (7, "Something newer than this Studio", Icon::Help),
    };
    Is { group: GROUPS[group], words, icon }
}

/// What an item of `kind` is, in words, and its icon.
pub(in crate::ui::screens) fn words_of(kind: &str) -> (&'static str, Icon) {
    let is = is(kind);
    (is.words, is.icon)
}

/// `edits/kit.weap.yaml` as `kit`.
fn stem(path: &str) -> &str {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    file.split('.').next().filter(|s| !s.is_empty()).unwrap_or(file)
}

/// What an item is called: its tag's last part, else its file's.
fn name(item: &Value) -> String {
    let words = |k: &str| item[k].as_str().filter(|s| !s.is_empty());
    words("tag").or_else(|| words("source")).or_else(|| item["inputs"][0].as_str()).map_or_else(
        || is(item["kind"].as_str().unwrap_or_default()).words.to_owned(),
        |path| stem(path).replace('_', " "),
    )
}

/// The levels an item is for, in words.
fn levels(maps: &Value) -> String {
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
fn grouped<'a>(items: &'a [Value], find: &str) -> Vec<(&'static str, Vec<(usize, &'a Value)>)> {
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
    let pack = app.mappack_maps();
    names.iter().find(|n| app.maps().iter().chain(&pack).any(|map| map.eq_ignore_ascii_case(n))).map(|n| (*n).to_owned())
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
    fn item(&mut self, cx: &mut Cx<'_, '_>, dir: Option<&str>, item: &Value) -> Option<TextureId> {
        if let (Some(dir), Some(file)) = (dir, picture_file(item)) {
            return self.file(cx, dir, file).map(|(p, _)| p);
        }
        if is(item["kind"].as_str()?).group != GROUPS[0] {
            return None;
        }
        let [map] = item["maps"].as_array()?.as_slice() else { return None };
        let map = map.as_str()?;
        let picture = cx.app.halo2_card(map)?.picture.clone()?;
        cx.studio.map_list.picture(cx.gpu, &format!("{PICTURES}level:{map}"), &picture)
    }
}

/// What the page keeps of its cards.
#[derive(Default)]
pub(super) struct Cards {
    pub(super) find: String,
    pub(super) pictures: Pictures,
    shut: std::collections::BTreeSet<&'static str>,
}

impl Cards {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, read: &Value) {
        let ui = cx.ui;
        let items = read["items"].as_array().map_or(&[][..], Vec::as_slice);
        let w = ui.content_region_avail()[0];
        let area = [w, 8.0 * size::ROW];
        if items.is_empty() {
            let hint = "What you save while Studio works on this package goes in it";
            feedback::empty(ui, "package-nothing", Icon::Package, "There is nothing in it yet", hint, None, area);
            return;
        }
        let groups = grouped(items, &self.find);
        if groups.is_empty() {
            feedback::empty(ui, "package-none", Icon::Search, "Nothing in it by that name", "Try its kind, or the tag it changes", None, area);
            return;
        }
        for (group, rows) in groups {
            let mut open = !self.shut.contains(group);
            form::band(ui, &format!("package-{group}"), group, &rows.len().to_string(), &mut open);
            if open {
                self.shut.remove(group);
                self.grid(cx, read, &rows);
            } else {
                self.shut.insert(group);
            }
        }
    }

    fn grid(&mut self, cx: &mut Cx<'_, '_>, read: &Value, rows: &[(usize, &Value)]) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let across = (((ui.content_region_avail()[0] - GAP) / (CARD[0] + GAP)) as usize).max(1);
        for (at, (index, item)) in rows.iter().enumerate() {
            let cell = [(at % across) as f32, (at / across) as f32];
            ui.set_cursor_screen_pos([x + GAP + cell[0] * (CARD[0] + GAP), y + GAP + cell[1] * (CARD[1] + GAP)]);
            self.card(cx, read, *index, item);
        }
        end_at(ui, [x, y + GAP + rows.len().div_ceil(across) as f32 * (CARD[1] + GAP)]);
    }

    fn card(&mut self, cx: &mut Cx<'_, '_>, read: &Value, index: usize, item: &Value) {
        let ui = cx.ui;
        let kind = is(item["kind"].as_str().unwrap_or_default());
        let asset = item["asset"].as_str().unwrap_or_default();
        let (id, name) = (format!("package-item-{index}"), name(item));
        let wrong = item["edits_error"].as_str();
        let does = match wrong.map(str::to_owned).or_else(|| changed(item)) {
            Some(lines) => format!("{}, on {}.\n{lines}", kind.words, levels(&item["maps"])),
            None => format!("{}, on {}.", kind.words, levels(&item["maps"])),
        };
        let note = if wrong.is_some() { "Can't be read" } else { kind.words };
        let path = item["tag"].as_str().or(item["source"].as_str()).unwrap_or_default();
        let picked = cx.app.package_document.picked_item.as_deref() == Some(asset);
        let picture = self.pictures.item(cx, read["dir"].as_str(), item);
        let icon = if wrong.is_some() { Icon::Warning } else { kind.icon };
        let card = Card { id: &id, tip: Tip::new(&name, &does).note(path), note, picture, icon, selected: picked, off: None };
        let on = card.show(ui);
        if picked && std::mem::take(&mut cx.app.package_document.reveal_item) {
            ui.set_scroll_here_y(0.5);
        }
        if on.clicked {
            open(cx, item);
        }
        let local = read["editable"] == true;
        if local && on.key(ui, Key::Delete) {
            take_out(cx, read, index);
        }
        if let Some(_menu) = menu::context(ui, &id, &on) {
            if MenuRow::new("package-item-open", "Open").icon(Icon::Open).does("Opens it where it is edited").show(ui) {
                open(cx, item);
            }
            menu::rule(ui);
            let off = (!local).then_some("It comes with the game");
            let row = MenuRow::new("package-item-out", "Take out").icon(Icon::Remove).does("Takes it out of the package. Its file stays in the folder");
            if row.danger().off(off).show(ui) {
                take_out(cx, read, index);
            }
        }
    }
}

/// The first few values an `edits` item changes.
fn changed(item: &Value) -> Option<String> {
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

fn open(cx: &mut Cx<'_, '_>, item: &Value) {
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

    #[test]
    fn a_card_says_the_first_values_it_changes() {
        let set: Vec<Value> = (0..7).map(|n| json!({"path": format!("v{n}"), "value": n})).collect();
        let said = changed(&json!({"edits": [{"set": set}]})).unwrap();
        assert!(said.starts_with("v0 = 0\n") && said.ends_with("and 2 more"), "{said}");
        assert_eq!(changed(&json!({"kind": "sound"})), None);
    }
}
