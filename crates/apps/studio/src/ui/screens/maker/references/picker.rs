//! The pictures a person chooses for the next Make. A pick is local.
//! The run that is already in progress keeps its own reference snapshot.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use dear_imgui_rs::{Key, ListClipper, Ui};
use map::FourCC;

use super::{PASTE_KEY, dimensions, read};
use crate::app::map_pack::Picture;
use crate::app::{App, picture_files};
use crate::asset_maker::references::{Draft, MAX_REFERENCES, Reference, Role, Target};
use crate::ui::file_dialog::FileDialog;
use crate::ui::kit::button::Tool;
use crate::ui::kit::drag::{self, Cargo};
use crate::ui::kit::field;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::popup_anchor::Rect;
use crate::ui::kit::tile::{self, Small, Tile};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::words;
use crate::ui::screens::parts::leaf;
use crate::ui::shell::Cx;

const PICK: &str = "maker-reference-library";
const BITMAP: FourCC = FourCC(*b"bitm");
const ADD: &str = "Drop pictures here, or pick";

#[derive(Default)]
pub(super) struct Picker {
    images: HashMap<PathBuf, Option<Arc<Picture>>>,
    library: Library,
    history: History,
    focus: bool,
}

/// File drops, clipboard pastes and More like this can happen outside this
/// pane. Remember the resulting list too. A new draft never inherits picks.
#[derive(Default)]
struct History {
    serial: Option<u64>,
    lists: Vec<Vec<Reference>>,
    at: usize,
    jump: Option<usize>,
}

impl History {
    fn observe(&mut self, draft: &Draft) {
        if self.serial != Some(draft.serial) {
            *self = Self { serial: Some(draft.serial), ..Self::default() };
        }
        // Every attachment has a unique, immutable thumbnail path. Compare
        // that identity and the options, without scanning encoded pixels.
        let same = |r: &Reference| (r.role, r.picked, r.send_pixels);
        if let Some(old) = self.lists.get(self.at)
            && old.len() == draft.references.len()
            && old.iter().zip(&draft.references).all(|(a, b)| a.path == b.path && same(a) == same(b))
        {
            return;
        }
        self.lists.truncate(self.at + 1);
        self.lists.push(draft.references.clone());
        // Pixels are shared by Arc. Limit both the number of steps and
        // the memory held only for removed references.
        let mut seen = std::collections::HashSet::new();
        let mut extra = 0;
        let mut keep = 0;
        for list in self.lists.iter().rev().take(17) {
            for r in list {
                if seen.insert(&r.path) && keep > 0 {
                    extra += r.bytes.len();
                }
            }
            if keep > 1 && extra > 72 * 1024 * 1024 {
                break;
            }
            keep += 1;
        }
        self.lists.drain(..self.lists.len() - keep);
        self.at = keep - 1;
    }

    fn menu(&mut self, ui: &Ui) {
        if self.lists.len() < 2 {
            return;
        }
        menu::rule(ui);
        if self.at > 0 && MenuRow::new("maker-reference-undo", "Undo reference change")
            .does("Restore the previous list and choices for the next Make").show(ui)
        {
            self.jump = Some(self.at - 1);
        }
        if self.at + 1 < self.lists.len() && MenuRow::new("maker-reference-redo", "Redo reference change")
            .does("Bring back the reference change you undid").show(ui)
        {
            self.jump = Some(self.at + 1);
        }
    }
}

impl Picker {
    pub(super) fn focus(&mut self, focus: bool) {
        self.focus = focus;
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, w: f32) {
        let ui = cx.ui;
        let Some(draft) = cx.app.maker.ui.picture.as_mut() else { return };
        self.history.observe(draft);
        let mut remove = None;
        let mut pick = None;
        let count = draft.references.len();
        self.images.retain(|path, _| draft.references.iter().any(|r| r.path == *path));
        let (min, max) = layout::column_wide(ui, w, |column| {
            column.gap(space::word());
            column.put(|_| words::bold_text(ui, &cx.studio.fonts(), "Go by these pictures"));
            column.put(|width| {
                let gap = space::word();
                let mut sizes = vec![[tile::TILE; 2]; count];
                if count < MAX_REFERENCES {
                    let columns = layout::tile_columns(width, tile::TILE, gap, count + 1);
                    let mut parts = vec![Len::Is(tile::TILE); count % columns];
                    parts.push(Len::REST);
                    let left = layout::solve(&parts, width, gap).last().map_or(width, |(_, w)| *w);
                    let add = if left >= size::ICON + 2.0 * space::icon() { left } else { width };
                    sizes.push([add, tile::ADD_TILE]);
                }
                ui.group(|| {
                    layout::flow(ui, width, [gap; 2], &sizes, |i, cell| {
                        if let Some(reference) = draft.references.get_mut(i) {
                            let picture = read(&mut self.images, &reference.path);
                            let thumb = picture.as_ref().and_then(|pic| cx.studio.map_list.picture(cx.gpu, &format!("maker-reference-{i}"), pic));
                            let id = format!("maker-reference-thumb-{i}");
                            let does = if !reference.send_pixels {
                                "Make uses only words and measurements. Open for options."
                            } else if !reference.picked {
                                "Choose Use this picture before pressing Make to send it."
                            } else {
                                "Make sends this picture. Open for options."
                            };
                            let name = leaf(&reference.name);
                            let path = if name == reference.name { "" } else { reference.name.as_str() };
                            let tip = Tip::new(name, does).note(path).picture(thumb);
                            let hit = Small { id: &id, tip, picture: thumb, size: dimensions(picture.as_deref()), on: false }.show_in(ui, cell.size());
                            // The thumbnail can also receive Delete or the options menu.
                            if hit.hovered {
                                let area = cell.stick(Stick::TopRight, [size::FIELD; 2]);
                                let (min, max) = area.corners();
                                let over_close = ui.is_mouse_hovering_rect(min, max);
                                let remove_id = format!("maker-reference-remove-{i}");
                                let close = Tool::new(&remove_id, Icon::Close, "Remove", "Leave this picture out of the next Make").side(size::FIELD);
                                if area.draw(ui, |_| close.show(ui)).unwrap_or_default() || (over_close && hit.clicked) {
                                    remove = Some(i);
                                }
                            }
                            if hit.key(ui, Key::Delete) {
                                remove = Some(i);
                            }
                            let asked = hit.asks_menu(ui) || (hit.clicked && remove != Some(i));
                            if let Some(_menu) = menu::context_at(ui, &id, hit.rect(), asked) {
                                if reference_menu(ui, i, reference) {
                                    remove = Some(i);
                                }
                                self.history.menu(ui);
                            }
                        } else {
                            let add = Tile {
                                id: "maker-reference-add",
                                icon: Icon::Add,
                                tip: Tip::new(ADD, "Choose a picture from the Library, a file or the clipboard"),
                                on: false,
                                off: None,
                            };
                            if std::mem::take(&mut self.focus) {
                                ui.set_keyboard_focus_here();
                            }
                            if add.add(ui, cell.size()) {
                                let (min, max) = cell.corners();
                                pick = Some(Rect { min, max });
                            }
                        }
                    });
                });
                let mut max = ui.item_rect_max();
                let min = ui.item_rect_min();
                max[0] = min[0] + width;
                (min, max)
            })
        });
        if let Some(i) = remove {
            draft.references.remove(i);
        }
        if let Some(anchor) = pick {
            self.library.open(ui, cx.app, anchor);
        }
        if count < MAX_REFERENCES
            && let Some(pick) = self.library.show(ui, cx, &mut self.history)
        {
            cx.app.maker.ui.said = cx.app.make_picture_add(pick, Role::Style).err().map(Err);
        }
        let dropped = drag::land(ui, min, max, |item| match &item.what {
            Cargo::Tag { class, .. } if class.trim() != "bitm" => Some(Err("Choose a picture".into())),
            Cargo::Tag { .. } if count >= MAX_REFERENCES => Some(Err("Remove a reference first".into())),
            Cargo::Tag { .. } => Some(Ok("Add this picture as a reference".into())),
            _ => None,
        });
        if let Some(item) = dropped && let Cargo::Tag { path, .. } = item.what {
            let target = Target::Bitmap { bitmap: path, image: 0, package: None };
            cx.app.maker.ui.said = cx.app.make_picture_add(target, Role::Style).err().map(Err);
        }
        if let Some(at) = self.history.jump.take()
            && let Some(draft) = cx.app.maker.ui.picture.as_mut()
        {
            self.history.at = at;
            draft.references.clone_from(&self.history.lists[at]);
            cx.app.maker.ui.said = None;
        }
    }
}

/// Return true to remove this reference. A role change alone never selects
/// pixels that came from an API request.
fn reference_menu(ui: &Ui, i: usize, reference: &mut Reference) -> bool {
    if (!reference.picked || !reference.send_pixels)
        && MenuRow::new(&format!("maker-reference-use-{i}"), "Use this picture")
            .does("Include these pixels when you press Make").icon(Icon::Picture).show(ui)
    {
        reference.picked = true;
        reference.send_pixels = true;
    }
    if MenuRow::new(&format!("maker-reference-send-{i}"), "Words and measurements only")
        .does("Describe this reference without sending pixels").mark(!reference.send_pixels).show(ui)
    {
        reference.send_pixels = false;
    }
    menu::group(ui, "Use for");
    for (n, role) in [Role::Style, Role::Shape, Role::Colours].into_iter().enumerate() {
        if MenuRow::new(&format!("maker-reference-role-{i}-{n}"), role.label())
            .does("Choose what to take from this reference").radio(role == reference.role).show(ui)
        {
            reference.role = role;
        }
    }
    menu::rule(ui);
    if MenuRow::new(&format!("maker-reference-open-{i}"), "Open picture")
        .does("Open the local preview in its own app").icon(Icon::Open).show(ui)
    {
        super::super::open(&reference.path);
    }
    if MenuRow::new(&format!("maker-reference-copy-{i}"), "Copy source")
        .does(&reference.name).icon(Icon::Copy).show(ui)
    {
        crate::ui::console::copy_text(ui, &reference.name);
    }
    MenuRow::new(&format!("maker-reference-forget-{i}"), "Remove")
        .does("Leave this picture out of the next Make").key(Bound::Focused("Delete")).show(ui)
}

fn on_show(app: &App) -> Option<Target> {
    if let Some(picture) = app.front_doc().and_then(|doc| app.own_picture(doc)) {
        return Some(Target::Bitmap { bitmap: picture.tag, image: 0, package: Some(picture.package) });
    }
    if let Some(bitmap) = app.pixels.tag.as_deref().and_then(|tag| tag.strip_prefix("bitm:")) {
        return Some(app.bitmap_maker_target(bitmap, app.pixels.at.image as usize));
    }
    app.maker_like().map(|(bitmap, image)| app.bitmap_maker_target(&bitmap, image))
}

#[derive(Default)]
struct Library {
    words: String,
    pictures: Vec<(String, Option<String>)>,
    found: Vec<usize>,
    chosen: Option<(String, usize)>,
}

impl Library {
    fn open(&mut self, ui: &Ui, app: &mut App, anchor: Rect) {
        self.words.clear();
        self.pictures = app.tags.tags().iter().filter(|tag| tag.group == BITMAP).map(|tag| (tag.name.clone(), None)).collect();
        if let Ok(index) = app.index() {
            self.pictures.extend(index.library().into_iter()
                .filter(|row| row.key.group == BITMAP)
                .map(|row| (row.key.path, None)));
        }
        for row in &app.package_set().listed {
            let Some(dir) = row.dir.as_ref().filter(|_| row.items.contains_key("bitmap")) else {
                continue;
            };
            let Ok(text) = hostfs::read_to_string(Path::new(dir).join(content::package::MANIFEST_FILE)) else {
                continue;
            };
            let Ok(manifest) = content::package::Manifest::from_toml(&text) else {
                continue;
            };
            self.pictures.extend(manifest.items.iter().filter_map(|item| {
                (item.kind == content::package::Kind::Bitmap)
                    .then(|| ::workspace::added_tag(item))
                    .flatten()
                    .map(|key| (key.path, Some(row.id.clone())))
            }));
        }
        self.pictures.sort_unstable();
        self.pictures.sort_by_cached_key(|(name, _)| leaf(name).to_ascii_lowercase());
        self.pictures.dedup();
        self.found = (0..self.pictures.len()).collect();
        self.chosen = None;
        menu::open_at(ui, PICK, Some(anchor));
    }

    fn show(&mut self, ui: &Ui, cx: &mut Cx<'_, '_>, history: &mut History) -> Option<Target> {
        let _menu = menu::popup(ui, PICK)?;
        let app = &mut *cx.app;
        let w = size::EMPTY_WIDTH;
        if let Some((bitmap, images)) = self.chosen.as_ref() {
            let mut result = None;
            if MenuRow::new("maker-pick-back", "Back").does("Find another picture").check(false).show(ui) {
                self.chosen = None;
                return None;
            }
            let height = (*images).min(12) as f32 * size::dialog_row();
            Area::here(ui, [w, height]).scroll(ui, "##maker-pick-images", |column| column.put(|_| {
                for i in ListClipper::new(*images).begin(ui).iter() {
                    let words = format!("Image {i}");
                    if MenuRow::new(&format!("maker-pick-image-{i}"), &words)
                        .icon(Icon::Picture)
                        .does("Add this image as a reference")
                        .show(ui)
                    {
                        result = Some(Target::Bitmap { bitmap: bitmap.clone(), image: i, package: None });
                    }
                }
            }));
            return result;
        }
        let files_off = host_shell::can(host_shell::Offer::Dialogs).err()
            .or((!cx.studio.dialogs).then_some("The file picker needs the window"));
        if MenuRow::new("maker-reference-file", "Choose a file")
            .does("Add a picture from this computer").icon(Icon::Open).off(files_off).show(ui)
        {
            if let Some(path) = FileDialog::new().set_title("Choose a reference picture")
                .add_filter("Pictures", &picture_files::KINDS).pick_file()
            {
                app.maker.ui.said = app.make_picture_add_file(&path, Role::Style).err().map(Err);
            }
            return None;
        }
        let paste_off = host_shell::can(host_shell::Offer::CopyPicture).err()
            .map(|_| "This system does not offer a picture clipboard");
        if MenuRow::new("maker-reference-paste", "Paste")
            .does("Add a picture copied from another app").icon(Icon::Paste)
            .key(Bound::Panel(PASTE_KEY)).off(paste_off).show(ui)
        {
            app.maker.ui.said = app.make_picture_paste().err().map(Err);
            return None;
        }
        if let Some(target) = on_show(app)
            && MenuRow::new("maker-reference-shown", "Use open picture")
                .does("Add the picture open in the Picture tab").icon(Icon::Picture).show(ui)
        {
            return Some(target);
        }
        history.menu(ui);
        menu::rule(ui);
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        let changed = field::search(
            ui,
            "maker-pick-find",
            Tip::new("Find a picture", "Searches Library pictures by name"),
            "Find a picture in the Library",
            &mut self.words,
            size::SHELF_SEARCH.min(w),
        );
        if changed {
            let query = self.words.to_ascii_lowercase();
            self.found.clear();
            for (i, (bitmap, package)) in self.pictures.iter().enumerate() {
                let path = bitmap.to_ascii_lowercase();
                if query.split_whitespace().all(|word| path.contains(word) || package.as_ref().is_some_and(|p| p.contains(word))) {
                    self.found.push(i);
                }
            }
        }
        let found = &self.found;
        let mut hit = None;
        let height = found.len().clamp(1, 12) as f32 * size::dialog_row();
        Area::here(ui, [w, height]).scroll(ui, "##maker-pick-pictures", |column| column.put(|w| {
            if changed {
                ui.set_scroll_y(0.0);
            }
            if found.is_empty() {
                menu::group(ui, "No pictures match");
            }
            let caption = layout::solve(&[Len::REST, Len::Is(size::DIALOG_BUTTON[0])], w, 0.0)[0].1;
            for row in ListClipper::new(found.len()).begin(ui).iter() {
                let i = found[row];
                let (bitmap, package) = &self.pictures[i];
                let info = format!("{} · {bitmap}", package.as_deref().unwrap_or("Map picture"));
                // Keep the popup open until we know if the atlas needs
                // another choice. Read its image count only on a pick.
                let label = words::fit(ui, leaf(bitmap), caption);
                if MenuRow::new(&format!("maker-pick-bitmap-{i}"), &label)
                    .icon(Icon::Picture).does(&info).check(false).show(ui)
                {
                    hit = Some((bitmap.clone(), package.clone()));
                }
            }
        }));
        let (bitmap, package) = hit?;
        if package.is_none() && let Ok(count) = app.make_bitmap_images(&bitmap) && count > 1 {
            self.chosen = Some((bitmap, count));
            return None;
        }
        ui.close_current_popup();
        Some(Target::Bitmap { bitmap, image: 0, package })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::graph::tests::Temp;
    use crate::app::tag_tests;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::imagegen::fake::FakeSource;
    use crate::script::{Button, Step};

    #[test]
    fn picking_a_reference_and_editing_its_role_never_starts_a_job() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        for room in [[1440.0, 900.0], [1000.0, 700.0]] {
            let temp = Temp::new("reference-strip");
            let dir = temp.path("map");
            std::fs::create_dir_all(&dir).unwrap();
            let map = scenario_edit::fixture::fixture_with_textured_bsp();
            let (mut app, ..) = tag_tests::app_with_registry(&dir, map, tags::registry::Registry::builtin());
            let fake = Arc::new(FakeSource::new());
            app.imagegen.set_source(fake.clone());
            app.imagegen.set_root(temp.path("images"));
            app.make_picture_open(None, false).unwrap();
            let mut h = Headless::new(room, 1.0).unwrap();
            h.frames(&mut app, 4).unwrap();
            let click = |h: &mut Headless, app: &mut App, id: &str| {
                h.step(app, &Step::Click(id.into(), Button::Left)).unwrap();
            };
            click(&mut h, &mut app, "###maker-reference-add");
            h.scene.find("maker-pick-find").unwrap();
            click(&mut h, &mut app, "floor###menu-maker-pick-bitmap-");
            let draft = app.maker.ui.picture.as_mut().unwrap();
            assert_eq!(draft.references.len(), 1);
            assert!(draft.references[0].picked);
            // A tool can prepare a draft. Changing how a reference is
            // used must not silently let it send that picture.
            draft.references[0].picked = false;
            let thumb = "##maker-reference-thumb-0";
            h.step(&mut app, &Step::Click(thumb.into(), Button::Right)).unwrap();
            click(&mut h, &mut app, "###menu-maker-reference-role-0-2");
            let reference = &app.maker.ui.picture.as_ref().unwrap().references[0];
            assert_eq!(reference.role, Role::Colours);
            assert!(!reference.picked);
            click(&mut h, &mut app, thumb);
            click(&mut h, &mut app, "###menu-maker-reference-use-0");
            assert!(app.maker.ui.picture.as_ref().unwrap().references[0].picked);
            h.step(&mut app, &Step::Hover(thumb.into())).unwrap();
            click(&mut h, &mut app, "##maker-reference-remove-0");
            assert!(app.maker.ui.picture.as_ref().unwrap().references.is_empty());
            assert!(h.scene.find(thumb).is_err());
            h.scene.find("###maker-reference-add").unwrap();
            click(&mut h, &mut app, "###maker-reference-add");
            click(&mut h, &mut app, "###menu-maker-reference-undo");
            assert_eq!(app.maker.ui.picture.as_ref().unwrap().references.len(), 1);
            h.scene.find(thumb).unwrap();
            click(&mut h, &mut app, thumb);
            click(&mut h, &mut app, "###menu-maker-reference-redo");
            assert!(app.maker.ui.picture.as_ref().unwrap().references.is_empty());
            assert!(h.scene.find(thumb).is_err());
            assert!(fake.requests.lock().unwrap().is_empty());
        }
    }
}
