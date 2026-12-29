//! Compact shelves for saved poses and the first frame of a clip.

mod thumbs;

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::Arc;

use dear_imgui_rs::{Key, ListClipper, StyleVar, Ui, WindowHoveredFlags};

use crate::app::anim::player::{Clip, Entry};
use crate::app::anim::PoseModel;
use crate::app::art_reads::is_reading;
use crate::app::pose::{Character, Preset, RigBench};
use crate::app::pose_hand::ShelfPose;
use crate::app::{App, frame};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::card::Card;
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::field::{TextField, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Row;
use crate::ui::kit::stage::Stage;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::layout::{self, Area, Dock, Len, Pad};
use crate::ui::kit::touch::Touch;
use crate::ui::kit::{bar, feedback};
use crate::ui::pose::{PoseUi, short_name};
use crate::ui::shell::Cx;

use thumbs::{Cache, Prepared};

const KEEP_W: f32 = size::VALUE_ROW_INLINE;
const ITEM_W: f32 = size::LEVEL_CARD;
const PICTURES: &str = "rig-pose-shelf/";
const SAVED: &str = "rig-saved-poses";
const CLIPS: &str = "rig-clip-starts";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Saved,
    Clips,
    Kept(usize),
    Clip(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    Saved(String),
    Clip(String),
}

impl Item {
    fn from_cargo(cargo: &Cargo) -> Option<Self> {
        let Cargo::Entry { of, key } = cargo else { return None };
        match of.as_str() {
            SAVED => Some(Self::Saved(key.clone())),
            CLIPS => Some(Self::Clip(key.clone())),
            _ => None,
        }
    }

    fn id(&self) -> String {
        match self {
            Self::Saved(name) => format!("pose-{name}"),
            Self::Clip(name) => format!("pose-clip-{name}"),
        }
    }
}

struct Hover {
    frame: usize,
    row: Touch,
    revision: u64,
    name: String,
    prepared: Rc<Prepared>,
}

#[derive(Default)]
pub(super) struct Poses {
    typed: String,
    folded: [bool; 2],
    selected: Option<Item>,
    naming: Option<(String, bool)>,
    skeleton: Option<(u64, u64)>,
    thumbs: Cache,
    hover: Option<Hover>,
    hovered: Option<Item>,
    skip_hover: Option<Item>,
    preview: PoseUi,
    preview_model: Option<(u64, Option<PoseModel>)>,
    pending: Option<(Item, Option<u64>)>,
    unmatched: Vec<String>,
}

fn fits(name: &str, typed: &str) -> bool {
    let name = name.to_lowercase();
    typed.split_whitespace().all(|w| name.contains(&w.to_lowercase()))
}

fn lines(saved: &[Preset], clips: &[Entry], typed: &str, folded: [bool; 2], columns: usize) -> Vec<Vec<Line>> {
    let mut out = Vec::new();
    let searching = !typed.trim().is_empty();
    let mut group = |head, folded: bool, matches: Vec<Line>| {
        if !matches.is_empty() {
            out.push(vec![head]);
            if searching || !folded {
                out.extend(matches.chunks(columns).map(|row| row.to_vec()));
            }
        }
    };
    group(Line::Saved, folded[0], saved.iter().enumerate().filter(|(_, p)| fits(&p.name, typed)).map(|(i, _)| Line::Kept(i)).collect());
    group(Line::Clips, folded[1], clips.iter().enumerate().filter(|(_, e)| fits(&e.name, typed) || fits(&spoken(&e.name), typed)).map(|(i, _)| Line::Clip(i)).collect());
    out
}

fn spoken(clip: &str) -> String {
    clip.replace(':', ", ")
}

fn saved_revision(preset: &Preset, key: (u64, u64)) -> u64 {
    let mut hash = DefaultHasher::new();
    key.hash(&mut hash);
    preset.name.hash(&mut hash);
    preset.from.hash(&mut hash);
    for node in &preset.nodes {
        node.node.hash(&mut hash);
        node.rotation.map(|v| v.map(f32::to_bits)).hash(&mut hash);
        node.translation.map(|v| v.map(f32::to_bits)).hash(&mut hash);
    }
    hash.finish()
}

fn clip_revision(app: &App, entry: &Entry, key: (u64, u64)) -> u64 {
    let mut hash = DefaultHasher::new();
    key.hash(&mut hash);
    entry.name.hash(&mut hash);
    app.anim_graph_key(entry.graph).hash(&mut hash);
    match entry.clip {
        Clip::Doc(doc) => (doc, app.anim_doc(doc).ok().map(|d| d.revision())).hash(&mut hash),
        Clip::Retail { graph, index } => (graph, index).hash(&mut hash),
    }
    hash.finish()
}

fn say(app: &mut App, done: Result<String, String>, failure: &str) {
    app.pose.said = Some(done.map_err(|why| {
        app.log_refused(&why);
        failure.to_owned()
    }));
}

impl Poses {
    fn follow(&mut self, cx: &mut Cx<'_, '_>, c: &Character) -> (u64, u64) {
        let key = (c.doc, cx.app.bones_mark(c.graph));
        if self.skeleton != Some(key) {
            self.skeleton = Some(key);
            self.thumbs.clear();
            self.hover = None;
            self.hovered = None;
            self.skip_hover = None;
            self.pending = None;
            self.selected = None;
            self.unmatched.clear();
            self.preview_model = None;
            cx.studio.map_list.forget(cx.gpu, PICTURES);
        }
        key
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let Ok(character) = cx.app.pose_character().cloned() else { return };
        let key = self.follow(cx, &character);
        let ui = cx.ui;
        let room = cx.room;
        let mut pane = Dock::new(ui, Area::here(ui, room));
        if std::mem::take(&mut cx.app.pose.save_asked) {
            self.naming = Some((String::new(), false));
        }
        if let Some((item, serial)) = self.pending.take()
            && serial == cx.app.pose_serial()
        {
            self.apply(cx, &character, key, item);
        }
        pane.top(size::PANE_TOOLS, |head| self.tools(cx, head.width()));
        if self.naming.is_some() {
            pane.top(size::PANE_TOOLS, |area| self.name(cx, area));
        }
        let saved = cx.app.pose_presets().map(|presets| presets.to_vec());
        let presets = saved.as_deref().unwrap_or(&[]);
        if let Some(Item::Saved(name)) = &self.selected
            && !presets.iter().any(|p| p.name == *name)
        {
            self.selected = None;
            self.unmatched.clear();
        }
        let clips = cx.app.pose_clips();
        let entries = clips.as_deref().map_or(&[][..], Vec::as_slice);
        let before = self.hover.take();
        self.hovered = None;
        pane.rest().scroll(ui, "##rig-poses", |column| column.put(|width| {
            let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
            if let Err(why) = &saved {
                Row::new("poses-unread", "Saved poses could not be read").icon(Icon::Warning).does(why).list().says(ui);
            }
            if let Err(why) = &clips {
                let title = if is_reading(why) { "Reading clip starts" } else { "Clip starts could not be read" };
                Row::new("poses-clips-unread", title).icon(Icon::Clip).does(why).list().says(ui);
                if is_reading(why) {
                    crate::perf::keep_drawing("pose clip list");
                }
            }
            if !self.unmatched.is_empty() {
                let words = format!("{} could not be matched", frame::plural(self.unmatched.len(), "bone", "bones"));
                Row::new("poses-unmatched", &words).icon(Icon::Warning).does(&self.unmatched.join(", ")).list().says(ui);
            }
            let pictures = width >= size::DIALOG_WIDTH;
            let (cell, least, gap, height) = if pictures {
                let [card_w, photo] = size::POSE_CARD;
                (Len::Is(card_w), card_w, space::WORD, Card::swatch_height(photo))
            } else {
                (Len::REST, ITEM_W, 0.0, size::row())
            };
            let columns = layout::tile_columns(width, least, gap, usize::MAX);
            let cells = vec![cell; columns];
            let lines = lines(presets, entries, &self.typed, self.folded, columns);
            let mut remaining = lines.as_slice();
            while let Some((head, rest)) = remaining.split_first() {
                let next = rest.iter().position(|row| matches!(row.as_slice(), [Line::Saved | Line::Clips])).unwrap_or(rest.len());
                remaining = &rest[next..];
                match head.as_slice() {
                    [Line::Saved] => self.group(ui, 0, "Saved poses", presets.len()),
                    [Line::Clips] => self.group(ui, 1, "From the game", entries.len()),
                    _ => unreachable!("pose shelf rows follow a group"),
                }
                let rows = &rest[..next];
                for i in ListClipper::new(rows.len()).items_height(height).begin(ui).iter() {
                    layout::across(ui, [width, height], &cells, gap, |n, cell| {
                        cell.draw(ui, |area| match rows[i].get(n) {
                            Some(Line::Kept(n)) => self.kept(cx, &character, key, &presets[*n], area.width(), pictures),
                            Some(Line::Clip(n)) => self.clip(cx, &character, key, &entries[*n], area.width(), pictures),
                            _ => {}
                        });
                    });
                }
            }
            if lines.is_empty() && saved.is_ok() && clips.is_ok() {
                let (words, hint) = if self.typed.trim().is_empty() {
                    ("No poses yet", "Add saves the working pose")
                } else {
                    ("No matching poses", "Search for part of a name")
                };
                feedback::empty(ui, "rig-poses-none", Icon::Players, words, hint, None, [width, 3.0 * size::row()]);
            }
        }));
        if self.skip_hover != self.hovered {
            self.skip_hover = None;
        }
        if before.as_ref().map(|h| h.revision) != self.hover.as_ref().map(|h| h.revision) {
            crate::perf::keep_drawing("pose shelf hover changed");
        }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        let search_width = size::SHELF_SEARCH.min((width - 3.0 * size::TOOL - space::WORD).max(size::FORM_VALUE_MIN));
        bar::pane_bar(ui, "rig-poses-tools", width, search_width, |end, room| {
            if end == bar::End::Right {
                search(ui, "poses-find", Tip::new("Search poses", "Filters saved poses and clip starts by name"), "Search poses", &mut self.typed, room);
                return;
            }
            if Tool::new("poses-add", Icon::Add, "Add", "Saves the working pose under a name").key(Bound::Own("Cmd+S")).show(ui) {
                self.naming = Some((String::new(), false));
            }
            bar::next(ui);
            let saved = match self.selected.as_ref() {
                Some(Item::Saved(name)) => Some(name.clone()),
                _ => None,
            };
            let off = saved.is_none().then_some("Pick a saved pose first");
            if Tool::new("poses-duplicate", Icon::Duplicate, "Duplicate", "Copies the selected saved pose under a new name").off(off).show(ui)
                && let Some(name) = &saved
            {
                self.copy(cx.app, name);
            }
            bar::next(ui);
            if Tool::new("poses-delete", Icon::Delete, "Delete", "Removes the selected saved pose from the shelf").off(off).show(ui)
                && let Some(name) = &saved
            {
                self.delete(cx.app, name);
            }
        });
    }

    fn name(&mut self, cx: &mut Cx<'_, '_>, area: Area) {
        let ui = cx.ui;
        let Some((name, has_keys)) = &mut self.naming else { return };
        let content = area.pad(Pad::sides(space::ICON, 0.0));
        let cells = [Len::REST, Len::Is(KEEP_W)];
        let limit = [size::LEFT.0 + KEEP_W + space::icon(), content.height()];
        let mut keep = false;
        content.stick(layout::Stick::TopLeft, limit).draw(ui, |content| {
            layout::across(ui, content.size(), &cells, space::icon(), |n, cell| {
                cell.stick(layout::Stick::Left, [cell.width(), size::FIELD]).draw(ui, |field| {
                    if n == 0 {
                        if !std::mem::replace(has_keys, true) {
                            ui.set_keyboard_focus_here();
                        }
                        TextField::new("poses-name", Tip::new("Name", "The same name replaces the saved pose"), "Name the pose", field.width()).show(ui, name);
                    } else {
                        let off = name.trim().is_empty().then_some("Type a name first");
                        keep = Button::new("poses-keep", "Keep", "Saves the working pose under this name").width(field.width()).beside_field().off(off).show(ui);
                    }
                });
            });
        });
        let entered = cx.focused && !name.trim().is_empty() && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
        if keep || entered {
            let done = cx.app.pose_preset_save(name).map(|p| p.name.clone());
            if let Ok(name) = &done {
                self.selected = Some(Item::Saved(name.clone()));
                self.unmatched.clear();
                self.naming = None;
            }
            say(cx.app, done.map(|name| format!("Saved {name}")), "The working pose could not be saved");
        } else if cx.focused && ui.is_key_pressed(Key::Escape) {
            self.naming = None;
        }
    }

    fn group(&mut self, ui: &Ui, n: usize, words: &str, count: usize) {
        let open = !self.typed.trim().is_empty() || !self.folded[n];
        let icon = if open { Icon::FolderOpen } else { Icon::Folder };
        let hit = Row::new(&format!("poses-group-{n}"), words).icon(icon).note(&count.to_string()).tree(0, Some(open)).does("Folds or opens this shelf").show(ui);
        if hit.clicked || hit.opened {
            self.folded[n] = !open;
        } else if let Some(open) = hit.fold {
            self.folded[n] = !open;
        }
    }

    fn copy(&mut self, app: &mut App, name: &str) {
        let done = app.pose_preset_copy(name);
        if let Ok(copy) = &done {
            self.selected = Some(Item::Saved(copy.clone()));
            self.unmatched.clear();
        }
        say(app, done.map(|copy| format!("Saved a copy as {copy}")), "The saved pose could not be copied");
    }

    fn delete(&mut self, app: &mut App, name: &str) {
        let done = app.pose_preset_delete(name);
        if done.is_ok() {
            if self.selected.as_ref() == Some(&Item::Saved(name.to_owned())) {
                self.selected = None;
                self.unmatched.clear();
            }
            self.thumbs.remove(&Item::Saved(name.to_owned()).id());
            self.hover = None;
        }
        say(app, done.map(|()| format!("Removed {name}")), "The saved pose could not be removed");
    }

    fn prepared(&mut self, id: &str, revision: u64, c: &Character, load: impl FnOnce() -> Result<ShelfPose, String>) -> Result<Rc<Prepared>, String> {
        let revision = (revision, thumbs::paint());
        if let Some((rev, result)) = self.thumbs.get(id)
            && *rev == revision
        {
            return result.clone();
        }
        let ready = load().map(|start| {
            let picture = (start.has_keys() || start.unmatched.is_empty())
                .then(|| thumbs::project(c, &start)).flatten().map(Arc::new);
            Rc::new(Prepared { start, picture })
        });
        if ready.as_ref().is_err_and(|why| is_reading(why)) {
            crate::perf::keep_drawing("pose shelf thumbnail");
        } else {
            self.thumbs.insert(id.to_owned(), (revision, ready.clone()));
        }
        ready
    }

    fn kept(&mut self, cx: &mut Cx<'_, '_>, c: &Character, key: (u64, u64), preset: &Preset, width: f32, pictures: bool) {
        let item = Item::Saved(preset.name.clone());
        let revision = saved_revision(preset, key);
        let prepared = self.prepared(&item.id(), revision, c, || cx.app.pose_saved_start(preset));
        let source = format!("Saved on {}", short_name(&preset.from));
        self.row(cx, c, key, item, &preset.name, &source, Icon::Players, width, pictures, revision, prepared);
    }

    fn clip(&mut self, cx: &mut Cx<'_, '_>, c: &Character, key: (u64, u64), entry: &Entry, width: f32, pictures: bool) {
        let item = Item::Clip(entry.name.clone());
        let revision = clip_revision(cx.app, entry, key);
        let prepared = self.prepared(&item.id(), revision, c, || cx.app.pose_clip_start(&entry.name));
        self.row(cx, c, key, item, &spoken(&entry.name), "First frame", Icon::Clip, width, pictures, revision, prepared);
    }

    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, cx: &mut Cx<'_, '_>, c: &Character, key: (u64, u64), item: Item, name: &str, source: &str, icon: Icon, width: f32, pictures: bool, revision: u64, prepared: Result<Rc<Prepared>, String>) {
        let ui = cx.ui;
        let id = item.id();
        let picture = prepared.as_ref().ok().and_then(|p| p.picture.as_ref())
            .and_then(|pic| cx.studio.map_list.picture(cx.gpu, &format!("{PICTURES}{id}"), pic));
        let mut does = format!("{source}. Hover to preview. Click, press Return, or drag onto the character to apply.");
        let note = match &prepared {
            Ok(p) if !p.start.unmatched.is_empty() => {
                does.push_str(&format!(" Unmatched bones: {}.", p.start.unmatched.join(", ")));
                "Unmatched"
            }
            Err(why) if is_reading(why) => "Reading",
            Err(why) => {
                does = format!("This pose could not be read. {why}");
                "Unavailable"
            }
            _ => "",
        };
        let selected = self.selected.as_ref() == Some(&item);
        let (hit, opened) = if pictures {
            let tip = Tip::new(name, &does).note(note);
            let hit = Card { id: &id, tip, note, picture, icon, selected, off: None }
                .swatch(ui, [width, size::POSE_CARD[1]]);
            (hit, hit.clicked)
        } else {
            let row = Row::new(&id, name).icon(icon).picture(picture).note(note).list()
                .selected(selected, cx.focused).does(&does).show_width(ui, width);
            (row.at, row.clicked || row.opened)
        };
        if hit.hovered {
            self.hovered = Some(item.clone());
            if ui.is_key_pressed(Key::Escape) {
                self.skip_hover = Some(item.clone());
            }
            if self.skip_hover.as_ref() != Some(&item)
                && !drag::carrying()
                && let Ok(prepared) = &prepared
                && (prepared.start.has_keys() || prepared.start.unmatched.is_empty())
            {
                self.hover = Some(Hover { frame: ui.frame_count(), row: hit, revision, name: name.to_owned(), prepared: prepared.clone() });
            }
        }
        if prepared.as_ref().is_ok_and(|p| p.start.has_keys() || p.start.unmatched.is_empty()) {
            let (of, raw) = match &item {
                Item::Saved(name) => (SAVED, name),
                Item::Clip(name) => (CLIPS, name),
            };
            drag::carry(ui, &hit, || Carried {
                what: Cargo::Entry { of: of.to_owned(), key: raw.clone() },
                name: name.to_owned(),
                icon,
                picture,
                count: 1,
            });
        }
        if !drag::carrying() && (opened || hit.return_pressed(ui)) {
            self.apply(cx, c, key, item.clone());
        }
        if let Item::Saved(saved) = &item
            && let Some(_popup) = menu::context(ui, &id, &hit)
        {
            self.hover = None;
            self.skip_hover = Some(item.clone());
            if MenuRow::new("poses-menu-copy", "Copy pose").icon(Icon::Duplicate).does("Saves a copy of this pose under a new name").show(ui) {
                self.copy(cx.app, saved);
            }
            if MenuRow::new("poses-menu-delete", "Delete pose").icon(Icon::Delete).does("Removes this saved pose from the shelf").show(ui) {
                self.delete(cx.app, saved);
            }
        }
    }

    fn apply(&mut self, cx: &mut Cx<'_, '_>, c: &Character, key: (u64, u64), item: Item) {
        self.hover = None;
        self.skip_hover = Some(item.clone());
        self.pending = None;
        self.unmatched.clear();
        let id = item.id();
        let (name, ready) = match &item {
            Item::Saved(name) => {
                let preset = cx.app.pose_presets().and_then(|presets| presets.iter().find(|p| p.name == *name).cloned().ok_or_else(|| format!("No saved pose named {name:?}")));
                let ready = preset.and_then(|preset| {
                    let revision = saved_revision(&preset, key);
                    self.prepared(&id, revision, c, || cx.app.pose_saved_start(&preset))
                });
                (name.clone(), ready)
            }
            Item::Clip(name) => {
                let ready = cx.app.pose_clips().and_then(|clips| {
                    let entry = clips.iter().find(|entry| entry.name == *name).ok_or("This character has no such clip")?;
                    let revision = clip_revision(cx.app, entry, key);
                    self.prepared(&id, revision, c, || cx.app.pose_clip_start(name))
                });
                (spoken(name), ready)
            }
        };
        let start = match ready {
            Ok(prepared) => prepared,
            Err(why) if is_reading(&why) => {
                self.pending = Some((item, cx.app.pose_serial()));
                cx.app.pose.said = Some(Ok("Reading the clip start".to_owned()));
                crate::perf::keep_drawing("apply clip start");
                return;
            }
            Err(why) => {
                say(cx.app, Err(why), "The pose could not be applied");
                return;
            }
        };
        self.unmatched.clone_from(&start.start.unmatched);
        if !start.start.has_keys() && (!self.unmatched.is_empty() || matches!(item, Item::Saved(_))) {
            cx.app.pose.said = Some(Err("This pose has no matching bones to apply".to_owned()));
            self.selected = Some(item);
            return;
        }
        let done = cx.app.pose_apply_start(&start.start, format!("Apply {name}"));
        if done.is_ok() {
            self.selected = Some(item);
        }
        say(cx.app, done.map(|_| format!("Applied {name}")), "The pose could not be applied");
    }

    /// Call at the start of the Pose picture, before asking for its usual shot.
    /// A preview has its own render target and never writes to the pose document.
    pub(super) fn draw_preview(&mut self, cx: &mut Cx<'_, '_>, c: &Character) -> bool {
        if cx.app.pose.bench != RigBench::Pose {
            return false;
        }
        self.follow(cx, c);
        let ui = cx.ui;
        let Some(hover) = &self.hover else { return false };
        let [x, y] = ui.io().mouse_pos();
        if drag::carrying() || ui.is_key_pressed(Key::Escape)
            || ui.frame_count().saturating_sub(hover.frame) > 1
            || !(hover.row.min[0]..hover.row.max[0]).contains(&x)
            || !(hover.row.min[1]..hover.row.max[1]).contains(&y)
        {
            return false;
        }
        if self.preview_model.as_ref().is_none_or(|(rev, _)| *rev != hover.revision) {
            match cx.app.anim_doc_drawn(c.doc, c.object, hover.prepared.start.sample.clone(), 0.0) {
                Ok(face) => self.preview_model = Some((hover.revision, face.pose.model)),
                Err(why) if is_reading(&why.to_string()) => {
                    crate::perf::keep_drawing("pose shelf preview");
                    return false;
                }
                Err(_) => self.preview_model = Some((hover.revision, None)),
            }
        }
        let Some((_, Some(model))) = &self.preview_model else { return false };
        let scale = ui.io().display_framebuffer_scale();
        let pixels = std::array::from_fn(|i| (cx.room[i] * scale[i]).round().max(1.0) as u32);
        let Ok(texture) = self.preview.plain(cx.app, cx.gpu, c, model, hover.revision, cx.app.pose.view, pixels) else { return false };
        let words = format!("Preview: {}", hover.name);
        Stage {
            id: "rig-picture",
            tip: Tip::new(&words, "Move off the shelf to return to the working pose"),
            picture: Some(texture), icon: Icon::Players, words: &words, busy: false,
        }.show_as(ui, cx.room, &[], None);
        true
    }

    /// Call after drawing the regular Pose stage so the drop outline stays visible.
    pub(super) fn accept_drop(&mut self, cx: &mut Cx<'_, '_>, c: &Character, [a, b]: [[f32; 2]; 2]) -> bool {
        if cx.app.pose.bench != RigBench::Pose || !cx.ui.is_window_hovered_with_flags(WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM) {
            return false;
        }
        let Some(dropped) = drag::land(cx.ui, a, b, |carried| {
            Item::from_cargo(&carried.what).map(|_| Ok("Apply pose here".to_owned()))
        }) else { return false };
        let Some(item) = Item::from_cargo(&dropped.what) else { return false };
        let key = self.follow(cx, c);
        self.apply(cx, c, key, item);
        true
    }
}

#[cfg(test)]
mod tests;
