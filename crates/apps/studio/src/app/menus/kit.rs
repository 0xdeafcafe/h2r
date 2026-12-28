//! Where an icon of the catalogue goes on what is picked
//! (docs/apps/studio/design/hud-ui.md, "Icons"), and why it does not where it
//! can't. On a screen of ours the kit's own rules say; on one of the game's
//! and on a HUD it takes the place of the picture of the piece picked, as one
//! undo step.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::Front;
use crate::app::map_pack::Picture;
use crate::app::menus::parts::corner;
use crate::app::pieces::{SIZE, Sort, key_of};
use crate::app::screen_kit::ui_kit::dialog;
use crate::app::screen_kit::ui_kit::icons::{self, Art, Icon};
use crate::app::screen_kit::ui_kit::parts;
use crate::app::screen_kit::ui_kit::preview::retail_block;
use crate::app::tag_doc::ManyWrites;
use crate::app::ui_screens::edit::EditAction;
use crate::app::{Action, App, TagAction, tag_api};

/// The steps this makes, apart from those of others.
const RUNS: u64 = 1 << 58;
/// What a frame may spend reading them.
const BUDGET: Duration = Duration::from_millis(6);

/// Where an icon goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IconTo {
    /// The header of a settings dialog of ours.
    Header,
    /// This piece, which draws it in place of its picture.
    Piece(String),
    /// The end of the words of this piece.
    Text(String),
    /// The page itself, its top left corner here, from the middle.
    Page([i16; 2]),
}

impl IconTo {
    /// What is said of it as it is about to be put there.
    pub fn does(&self) -> &'static str {
        match self {
            Self::Header => "Puts it in the dialog's header",
            Self::Piece(_) => "The piece draws it in place of its picture",
            Self::Text(_) => "Puts it at the end of the text",
            Self::Page(_) => "Puts it on the page, to move and copy as a piece",
        }
    }
}

/// Kept for the life of a drag so the Properties pane can show exactly
/// what the canvas is offering, whichever pane draws first.
pub(crate) struct IconPreview {
    pub frame: usize,
    pub front: Front,
    pub icon: String,
    pub rev: Option<u64>,
    pub target: Result<Destination, String>,
}

pub(crate) struct Destination {
    pub to: IconTo,
    pub replaces: Option<String>,
    /// The incoming art (or the line of text), in picture pixels.
    pub at: [f32; 4],
    /// The outgoing rectangle to redraw, and the picture without that
    /// bitmap, or with the font mark appended.
    pub under: Option<([f32; 4], Arc<Picture>)>,
}

impl Destination {
    pub fn does(&self) -> String {
        match &self.replaces {
            Some(name) => format!("Replace {name}"),
            None => self.to.does().to_owned(),
        }
    }
}

fn bounds([x, y]: [i16; 2], size: [u16; 2]) -> [f32; 4] {
    let (x, y) = (SIZE[0] * 0.5 + f32::from(x), SIZE[1] * 0.5 - f32::from(y));
    [x, y, x + f32::from(size[0]), y + f32::from(size[1])]
}

/// Whether the header of a settings dialog shows `icon`.
pub fn in_header(icon: &Icon) -> bool {
    dialog::icon::check(&icon.name).is_ok()
}

/// Whether the game can draw `icon` on a page: one of its menus has the
/// picture, or its font the character.
fn on_page(icon: &Icon) -> bool {
    match &icon.art {
        Art::Glyph(_) => true,
        Art::Picture { tag, .. } => parts::BLOCKS.iter().any(|b| b.tag.eq_ignore_ascii_case(tag)),
    }
}

/// Where in the words of piece `id` the kit puts a character.
fn in_words(id: &str) -> parts::IconTo {
    let row = id.strip_suffix(".label").filter(|row| row.starts_with("row."));
    match row {
        Some(row) => parts::IconTo::Row { id: row.to_owned(), end: true },
        None => parts::IconTo::Widget { id: id.to_owned(), end: true },
    }
}

/// `at` is where the pointer is, in pixels of the picture.
fn on_ours(app: &mut App, front: &Front, screen: &str, icon: &Icon, piece: Option<&str>, at: Option<[f32; 2]>) -> Result<IconTo, String> {
    let text = piece.and_then(|id| app.pieces(front)?.iter().find(|p| p.id == id && p.text.is_some()).cloned());
    let doc = app.ui_screens.edit.ours.doc(screen)?;
    if let (Art::Glyph(_), Some(text)) = (&icon.art, text) {
        // The words of a part are changed as words are.
        if text.part.is_none() {
            doc.with_icon(&icon.name, &in_words(&text.id))?;
        }
        return Ok(IconTo::Text(text.id));
    }
    if doc.settings.is_some() {
        if !in_header(icon) {
            return Err("A dialog's header shows the pictures of game types and settings. Turn on Fits the header to see them".to_owned());
        }
        return Ok(IconTo::Header);
    }
    if !on_page(icon) {
        return Err("No menu of the game has this picture, so the game can't draw it on a page".to_owned());
    }
    let to = at.map_or_else(|| app.menus_room(front, icon.size), |at| corner(icon.size, at));
    app.ui_screens.edit.ours.doc(screen)?.with_icon(&icon.name, &parts::IconTo::Page(to))?;
    Ok(IconTo::Page(to))
}

/// What the Kit pane has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Views,
    Parts,
    Icons,
}

impl Tab {
    pub const ALL: [Self; 3] = [Self::Views, Self::Parts, Self::Icons];

    /// The word the calls use.
    pub fn key(self) -> &'static str {
        match self {
            Self::Views => "views",
            Self::Parts => "parts",
            Self::Icons => "icons",
        }
    }
}

/// What the Kit pane is asked to show, and which of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub tab: Tab,
    pub name: Option<String>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Where `icon` goes on `front`, `piece` the one picked on it and `at`
    /// where on the picture it is dropped.
    pub fn menus_icon_to(&mut self, front: Option<&Front>, piece: Option<&str>, at: Option<[f32; 2]>, icon: &Icon) -> Result<IconTo, String> {
        let front = front.ok_or("Pick a screen or a HUD first")?;
        if let Some(why) = self.flat_refusal(front) {
            return Err(why);
        }
        match front {
            Front::Ours(screen) => return on_ours(self, front, screen, icon, piece, at),
            Front::Package(_) => return Err("A HUD of a package draws the pictures its file has. Properties lists them".to_owned()),
            Front::Parts => return Err("This has no pieces to put it on".to_owned()),
            Front::Menu(_) | Front::Hud(_) => {}
        }
        if self.menus_open().as_ref() != Some(front) {
            return Err("Open it first, to change its pieces".to_owned());
        }
        let Art::Picture { tag, .. } = &icon.art else {
            return Err("Its words are strings. Type this into one in Strings".to_owned());
        };
        let id = piece.ok_or("Pick the piece that will draw it first")?;
        let pieces = self.pieces(front).ok_or("It is still being read")?;
        let on = pieces.iter().find(|p| p.id == id).ok_or("Pick the piece that will draw it first")?;
        if on.sort != Sort::Picture {
            return Err("The piece picked is no picture. Pick one".to_owned());
        }
        if matches!(front, Front::Menu(_)) && retail_block(0, id).is_err() {
            return Err("This picture belongs to another part of the menu. Pick a separate picture".to_owned());
        }
        if tag_api::find_tag(self.shown_tags(), &format!("bitm:{tag}")).is_none() {
            return Err(format!("The map that is open does not have it. It is for: {}", icon.place.words().to_lowercase()));
        }
        Ok(IconTo::Piece(id.to_owned()))
    }

    /// Resolve from the live document. Even a drop on the same spot goes
    /// through menus_icon_to again when the action is dispatched.
    pub(crate) fn menus_icon_preview(&mut self, front: &Front, piece: Option<&str>, at: [f32; 2], icon: &Icon) -> Result<Destination, String> {
        let to = self.menus_icon_to(Some(front), piece, Some(at), icon)?;
        let mut replaces = None;
        let mut under = None;
        let rect = match &to {
            IconTo::Page(corner) => bounds(*corner, icon.size),
            IconTo::Header => {
                let Front::Ours(name) = front else { return Err("Choose a settings dialog".into()) };
                let settings = self.ui_screens.edit.ours.doc(name)?.settings.as_ref();
                if let Some(old) = settings.and_then(|s| s.icon.as_deref()) {
                    replaces = Some(icons::named(old).map_or_else(|| "header picture".to_owned(), |i| i.words.clone()));
                }
                // A settings dialog draws its game type as its first art
                // widget. Use its animated position when it is on screen.
                if let Some(p) = self.pieces(front).and_then(|all| all.iter().find(|p| p.id == "art.0").cloned()) {
                    under = self.ui_screens.icon_trial(&p.id, None).map(|pic| (p.at, pic));
                    p.at
                } else {
                    bounds(dialog::QUICK_PICTURE.at, dialog::QUICK_PICTURE_SIZE)
                }
            }
            IconTo::Text(id) | IconTo::Piece(id) => {
                let pieces = self.pieces(front).ok_or("The picture is being read")?;
                let p = pieces.iter().find(|p| p.id == *id).ok_or("Choose a visible piece")?;
                if let Art::Glyph(c) = icon.art {
                    under = self.ui_screens.icon_trial(id, Some(c)).map(|pic| (p.at, pic));
                    p.at
                } else {
                    replaces = Some(p.name.clone());
                    let size = icon.size.map(f32::from);
                    if front.is_hud() {
                        // Reading a sequence and drawing the other widgets can
                        // open the level. Retain the answer until the HUD or
                        // the target changes. icon_writes checks it on drop.
                        let rev = self.flat_rev(front);
                        if let Some(last) = &self.menus.icon_preview
                            && last.front == *front && last.icon == icon.name && last.rev == rev
                            && let Ok(old) = &last.target
                            && old.to == to
                        {
                            return Ok(Destination { to, at: old.at, replaces, under: old.under.clone() });
                        }
                        let Art::Picture { tag, image } = &icon.art else { return Err("Choose a picture".into()) };
                        let bitmap = tag_api::find_tag(self.shown_tags(), &format!("bitm:{tag}")).ok_or("The level lacks this picture")?;
                        self.disc().read(("a HUD icon sequence", (u64::from(bitmap.0) << 16) | *image as u64), || {
                            self.bitmap_sequence(bitmap, usize::try_from(*image).unwrap_or(0))
                        }).map_err(|why| if crate::app::art_reads::is_reading(&why) { why } else { "This image has no sequence the HUD can draw".to_owned() })?;
                        let key = key_of(id).ok_or("This piece has no picture")?;
                        let state = self.hud.state.clone();
                        let canvas = self.hud.read("the HUD beneath a picture", |s| {
                            s.draw_only(&state, &|k| k != key).map(|pic| pic.canvas).ok_or_else(|| "The HUD could not be drawn".to_owned())
                        })?;
                        under = Some((p.at, Arc::new(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba })));
                        let widget = self.hud.session.as_ref().and_then(|s| s.hud()?.widget(key)).ok_or("Choose a HUD picture")?;
                        let point = p.held.map(|[_, point]| point).ok_or("This HUD picture has no anchor")?;
                        let r = hud_edit::place::bitmap_rect(point, size, widget.registration(state.mode));
                        [r.x0, r.y0, r.x1, r.y1]
                    } else {
                        if let Some((tag, index)) = self.ui_screens.widget_bitmap(id)
                            && let Some(old) = icons::all().iter().find(|i| {
                                matches!(&i.art, Art::Picture { tag: path, image } if path.eq_ignore_ascii_case(&tag) && usize::try_from(*image) == Ok(index))
                            })
                        {
                            replaces = Some(old.words.clone());
                        }
                        under = self.ui_screens.icon_trial(id, None).map(|pic| (p.at, pic));
                        let [x, y, ..] = p.at;
                        [x, y, x + size[0], y + size[1]]
                    }
                }
            }
        };
        Ok(Destination { to, at: rect, replaces, under })
    }

    /// The names of the icons that go on `front`, `piece` the one picked on
    /// it.
    pub fn menus_icons_for(&mut self, front: Option<&Front>, piece: Option<&str>) -> HashSet<&'static str> {
        let of_map = matches!(front, Some(Front::Menu(_) | Front::Hud(_)));
        let there: HashSet<String> = if of_map { self.shown_tags().tags().iter().filter(|t| &t.group.0 == b"bitm").map(|t| t.name.clone()).collect() } else { HashSet::new() };
        let settings = self.menus_settings(front);
        // What goes for one picture, or one character, goes for all of them.
        let mut goes: HashMap<bool, bool> = HashMap::new();
        let mut fits = |icon: &'static Icon| {
            let glyph = matches!(icon.art, Art::Glyph(_));
            let has = match &icon.art {
                Art::Picture { tag, .. } if of_map => there.contains(tag),
                Art::Picture { .. } if settings => in_header(icon),
                _ => on_page(icon),
            };
            has && *goes.entry(glyph).or_insert_with(|| self.menus_icon_to(front, piece, None, icon).is_ok())
        };
        icons::all().iter().filter(|icon| fits(*icon)).map(|icon| icon.name.as_str()).collect()
    }

    /// `front` is a settings dialog of ours, whose header has a picture.
    pub fn menus_settings(&mut self, front: Option<&Front>) -> bool {
        let Some(Front::Ours(screen)) = front else { return false };
        self.ui_screens.edit.ours.doc(screen).is_ok_and(|doc| doc.settings.is_some())
    }

    /// Puts icon `name` on `front`: on `piece` where it goes on one, or on
    /// the page at `at`.
    pub(crate) fn menus_use_icon(&mut self, front: &Front, piece: Option<&str>, at: Option<[f32; 2]>, name: &str) -> Result<(), String> {
        let icon = icons::named(name).ok_or_else(|| format!("there is no icon {name:?}"))?;
        match self.menus_icon_to(Some(front), piece, at, icon)? {
            IconTo::Header => self.dispatch(Action::UiEdit(EditAction::SetHeader { icon: icon.name.clone() })),
            IconTo::Page(at) => self.dispatch(Action::UiEdit(EditAction::AddIcon { icon: icon.name.clone(), to: parts::IconTo::Page(at) })),
            IconTo::Text(id) if !self.pieces(front).is_some_and(|all| all.iter().any(|p| p.id == id && p.part.is_some())) => {
                self.dispatch(Action::UiEdit(EditAction::AddIcon { icon: icon.name.clone(), to: in_words(&id) }));
            }
            IconTo::Text(id) => {
                let Art::Glyph(c) = icon.art else { return Err("it is no character".to_owned()) };
                let widget = self.ui_screens.edit_widget(&id)?;
                let text = format!("{} {c}", widget.text().unwrap_or_default());
                self.dispatch(Action::UiEdit(EditAction::SetText { id, text }));
            }
            IconTo::Piece(id) => {
                let action = self.icon_writes(front, &id, icon)?;
                self.dispatch(Action::Tag(action));
                self.dispatch(Action::Tag(TagAction::Seal));
            }
        }
        Ok(())
    }

    /// The writes that make piece `id` of the menu or HUD open draw `icon`:
    /// its bitmap, and which image of it.
    fn icon_writes(&mut self, front: &Front, id: &str, icon: &Icon) -> Result<TagAction, String> {
        let Art::Picture { tag: bitmap, image } = &icon.art else { return Err("it is no picture".to_owned()) };
        let (class, name) = match front {
            Front::Menu(tag) => ("wgit", tag),
            Front::Hud(tag) => ("nhdt", tag),
            _ => return Err("it is of no map".to_owned()),
        };
        let tag = tag_api::find_tag(self.shown_tags(), &format!("{class}:{name}")).ok_or("the map that is open does not have it")?;
        let (base, images, to): (String, &[&str], i64) = if class == "wgit" {
            let (list, index) = retail_block(0, id)?;
            (format!("{list}[{index}]"), &["image"], i64::from(*image))
        } else {
            let key = key_of(id).ok_or("it has no such piece")?;
            let of = tag_api::find_tag(self.shown_tags(), &format!("bitm:{bitmap}")).ok_or("the map that is open does not have it")?;
            // A HUD names a sequence of its bitmap, in each shape.
            let n = self.bitmap_sequence(of, usize::try_from(*image).unwrap_or(0))?;
            (format!("bitmap_widgets[{}]", key.index), &["sequence_full", "sequence_half", "sequence_quarter"], i64::from(n))
        };
        let mut fields = vec![(format!("{base}.bitmap"), json!(format!("bitm:{bitmap}")))];
        fields.extend(images.iter().map(|field| (format!("{base}.{field}"), json!(to))));
        let mut writes = Vec::new();
        for (path, value) in &fields {
            match tag_api::set_field(self.shown_tags(), tag, path, value)? {
                TagAction::Write(write) => writes.push((write.tag, write.address, write.bytes)),
                _ => return Err(format!("{path} is not a plain field")),
            }
        }
        self.menus.icons_put += 1;
        Ok(TagAction::WriteMany(ManyWrites { label: format!("{} on {id}", icon.words), run: RUNS + self.menus.icons_put, writes }))
    }

    /// The picture of `icon`, once [`Self::menus_draw_icons`] has read it:
    /// the menu's map has it, or the level that is open. `None` in it: there
    /// is none, as of a character, which the font has.
    pub fn menus_icon(&self, icon: &Icon) -> Option<Option<Arc<Picture>>> {
        match self.ui_screens.icon(&icon.name)? {
            Some(picture) => Some(Some(picture)),
            None => match self.menus.level_icons.get(&icon.name) {
                Some((of, picture)) if *of == self.shown_tags().tags().len() => Some(picture.clone()),
                _ if matches!(icon.art, Art::Glyph(_)) => Some(None),
                _ => None,
            },
        }
    }

    /// Reads the pictures of `wanted` that are not there, a few a frame.
    pub fn menus_draw_icons(&mut self, wanted: &[&Icon]) {
        self.ui_screens.draw_icons(wanted, BUDGET);
        let of = self.shown_tags().tags().len();
        // One of the level's a frame: each opens its map.
        for icon in wanted {
            let Art::Picture { tag, image } = &icon.art else { continue };
            if self.ui_screens.icon(&icon.name) != Some(None) || self.menus.level_icons.get(&icon.name).is_some_and(|(at, _)| *at == of) {
                continue;
            }
            let id = tag_api::find_tag(self.shown_tags(), &format!("bitm:{tag}"));
            let read = id.map(|id| {
                let image = usize::try_from(*image).unwrap_or(0);
                self.disc().read(("an icon of the level", (u64::from(id.0) << 16) | image as u64), || self.bitmap_picture(id, image))
            });
            if matches!(&read, Some(Err(why)) if crate::app::art_reads::is_reading(why)) {
                return;
            }
            let opened = read.is_some();
            self.menus.level_icons.insert(icon.name.clone(), (of, read.and_then(Result::ok).map(Arc::new)));
            if opened {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Pick;
    use crate::app::screen_kit::ui_kit::data;
    use crate::app::screen_kit::ui_kit::views::{self, Options};
    use crate::app::ui_screens::UiScreens;

    fn on(screen: &str) -> (App, Front) {
        let mut app = App::new();
        app.ui_screens.edit.ours.set_checkout(None);
        let states = UiScreens::tree().into_iter().find(|(n, _)| *n == screen).unwrap().1;
        app.dispatch(Action::UiPick(Pick::Native { screen: screen.into(), state: states[0].clone() }));
        (app, Front::Ours(screen.to_owned()))
    }

    /// A screen of ours that has `is`.
    fn screen(is: impl Fn(&data::ScreenDoc) -> bool) -> String {
        let all = UiScreens::tree();
        all.iter().find(|(n, _)| data::screen(n).is_some_and(|d| is(&d))).map(|(n, _)| (*n).to_owned()).expect("a screen has it")
    }

    #[test]
    fn an_icon_goes_in_the_header_of_a_settings_dialog_in_one_step() {
        let name = screen(|d| d.settings.as_ref().is_some_and(|s| s.icon.is_some()));
        let (mut app, front) = on(&name);
        let was = app.ui_screens.edit.ours.doc(&name).unwrap().settings.clone().unwrap().icon;
        let icon = icons::all().iter().find(|i| in_header(i) && Some(&i.name) != was.as_ref()).unwrap();
        assert_eq!(app.menus_icon_to(Some(&front), None, None, icon), Ok(IconTo::Header));
        app.menus_use_icon(&front, None, None, &icon.name).unwrap();
        let now = |app: &mut App| app.ui_screens.edit.ours.doc(&name).unwrap().settings.clone().unwrap().icon;
        assert_eq!(now(&mut app).as_ref(), Some(&icon.name));
        app.ui_screens.edit.ours.undo().unwrap();
        assert_eq!(now(&mut app), was);
        let other = icons::all().iter().find(|i| matches!(i.art, Art::Picture { .. }) && !in_header(i)).unwrap();
        assert!(app.menus_icon_to(Some(&front), None, None, other).unwrap_err().contains("header"));
    }

    #[test]
    fn trying_a_mark_or_free_picture_never_changes_the_page() {
        let (mut app, front) = on("kit.example");
        let glyph = icons::all().iter().find(|i| matches!(i.art, Art::Glyph(_))).unwrap();
        let was = app.ui_screens.edit_widget("title").unwrap();
        let trial = app.menus_icon_preview(&front, Some("title"), [120.0, 100.0], glyph).unwrap();
        assert_eq!(trial.to, IconTo::Text("title".into()));
        assert!(trial.under.is_some());
        assert_eq!(app.ui_screens.edit_widget("title").unwrap(), was);

        let (mut app, front) = on("layout.list");
        let picture = icons::all().iter().find(|i| matches!(i.art, Art::Picture { .. }) && on_page(i)).unwrap();
        let trial = app.menus_icon_preview(&front, None, [0.0, 0.0], picture).unwrap();
        let corner = corner(picture.size, [0.0, 0.0]);
        assert_eq!(trial.to, IconTo::Page(corner));
        assert_eq!(trial.at, bounds(corner, picture.size));
        assert!(app.ui_screens.edit.ours.doc("layout.list").unwrap().parts.is_empty());
    }

    #[test]
    fn an_icon_that_goes_nowhere_says_why() {
        let (mut app, front) = on("kit.example");
        let picture = icons::all().iter().find(|i| matches!(i.art, Art::Picture { .. })).unwrap();
        let on_a_page = icons::all().iter().find(|i| matches!(i.art, Art::Picture { .. }) && on_page(i)).unwrap();
        let glyph = icons::all().iter().find(|i| matches!(i.art, Art::Glyph(_))).unwrap();
        assert!(app.menus_icon_to(None, None, None, picture).unwrap_err().contains("Pick"));
        let no_menu = icons::all().iter().find(|i| !on_page(i)).unwrap();
        assert!(app.menus_icon_to(Some(&front), None, None, no_menu).unwrap_err().contains("can't draw it"));
        assert!(app.menus_icon_to(Some(&front), None, None, glyph).unwrap_err().contains("view"), "it is on none, which has the room");
        assert_eq!(app.menus_icon_to(Some(&front), Some("title"), None, glyph), Ok(IconTo::Text("title".to_owned())));
        let Art::Glyph(c) = glyph.art else { unreachable!() };
        app.menus_use_icon(&front, Some("title"), None, &glyph.name).unwrap();
        assert!(app.ui_screens.edit_widget("title").unwrap().text().unwrap().ends_with(c));
        // On a view it goes on the page, round the pointer.
        let (mut app, front) = on("layout.list");
        let middle = SIZE.map(|v| v * 0.5);
        let to = corner(on_a_page.size, middle);
        assert_eq!(app.menus_icon_to(Some(&front), None, Some(middle), on_a_page), Ok(IconTo::Page(to)));
        app.menus_use_icon(&front, None, Some(middle), &on_a_page.name).unwrap();
        let doc = app.ui_screens.edit.ours.doc("layout.list").unwrap();
        assert_eq!(doc.parts.values().map(|u| (u.icon.clone(), u.at)).collect::<Vec<_>>(), [(Some(on_a_page.name.clone()), to)]);
        assert!(app.menus_icons_for(Some(&front), None).contains(on_a_page.name.as_str()));
    }

    #[test]
    fn a_screen_is_put_on_a_view_and_its_option_changed_each_in_one_step() {
        let name = views::named("list").unwrap().page;
        let (mut app, _) = on(name);
        let doc = |app: &mut App| app.ui_screens.edit.ours.doc(name).unwrap().clone();
        let was = doc(&mut app);
        let place = |doc: &data::ScreenDoc| doc.options.get("place").map(ToString::to_string);
        let to = if place(&was).as_deref() == Some("right") { "left" } else { "right" };
        app.dispatch(Action::UiEdit(EditAction::SetOption { name: "place".into(), value: Some(to.into()) }));
        assert_eq!(place(&doc(&mut app)).as_deref(), Some(to));
        app.dispatch(Action::UiEdit(EditAction::SetOption { name: "place".into(), value: None }));
        assert_eq!(place(&doc(&mut app)), None);
        app.ui_screens.edit.ours.undo().unwrap();
        app.ui_screens.edit.ours.undo().unwrap();
        assert_eq!(doc(&mut app), was);
        app.dispatch(Action::UiEdit(EditAction::SetView { view: "list".into(), options: Options::new() }));
        assert!(doc(&mut app).options.is_empty());
        app.dispatch(Action::UiEdit(EditAction::SetView { view: "no-such-view".into(), options: Options::new() }));
        assert_eq!(doc(&mut app).view.as_deref(), Some("list"), "what is refused changes nothing");
    }
}
