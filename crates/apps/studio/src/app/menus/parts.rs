//! The parts of the kit on the screen that is open
//! (docs/apps/studio/design/hud-ui.md, "Parts"): where one goes, why it does
//! not, and what the piece picked has of one.

use hud_kit::parts::At;

use super::Front;
use crate::app::package_hud::PackageHudAction;
use crate::app::pieces::{Piece, SIZE, room};
use crate::app::screen_kit::ui_kit::parts::{self, Part};
use crate::app::screen_kit::ui_kit::{icons, layout};
use crate::app::ui_screens::edit::EditAction;
use crate::app::ui_screens::edit::ours::parts::own_words;
use crate::app::{Action, App};

/// The part or the icon a piece is of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnScreen {
    /// Its id on the screen.
    pub id: String,
    /// Its name in the kit.
    pub name: String,
    pub words: String,
    pub icon: bool,
    /// What the part says there when the screen does not.
    pub own: Option<String>,
}

/// Where a part goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartTo {
    /// Its corner on a page, in the kit's units from the middle.
    Page([i16; 2]),
    /// On a HUD, or where the game puts it when there is no place.
    Hud(Option<At>),
}

impl PartTo {
    pub fn does(&self) -> &'static str {
        match self {
            Self::Page(_) | Self::Hud(Some(_)) => "Puts it there",
            Self::Hud(None) => "Adds it. The game says where it is",
        }
    }
}

/// The corner, in the kit's units from the middle, that puts a thing of
/// `size` round `at` in pixels of the picture, kept on the page.
pub(crate) fn corner(size: [u16; 2], at: [f32; 2]) -> [i16; 2] {
    let [wide, tall] = size.map(f32::from);
    let safe = layout::SAFE;
    let x = at[0] - (SIZE[0] + wide) * 0.5;
    let y = (SIZE[1] + tall) * 0.5 - at[1];
    let within = |v: f32, least: f32, most: f32| v.round().min(most).max(least) as i16;
    [
        within(x, safe.left.into(), f32::from(safe.right) - wide),
        within(y, f32::from(safe.bottom) + tall, safe.top.into()),
    ]
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Where a thing of `size` goes on `front` by itself: a free place, or
    /// the middle where there is none.
    pub(super) fn menus_room(&mut self, front: &Front, size: [u16; 2]) -> [i16; 2] {
        let safe = self.menu_safe();
        let pieces = self.pieces(front);
        let wide = size.map(f32::from);
        let free = pieces.and_then(|all| room(wide, &all, safe));
        corner(size, free.map_or(SIZE.map(|v| v * 0.5), |[x, y]| [x + wide[0] * 0.5, y + wide[1] * 0.5]))
    }

    /// Where part `name` goes on `front`, round `at` in pixels or in a free
    /// place, or why it can't be put there.
    pub fn menus_part_to(&mut self, front: Option<&Front>, name: &str, at: Option<[f32; 2]>) -> Result<PartTo, String> {
        let front = front.ok_or("Pick a screen or a HUD first")?;
        if let Front::Package(hud) = front {
            if let Some(why) = self.flat_refusal(front) {
                return Err(why);
            }
            self.package_follow(hud)?;
            let part = self.package_huds.part(name).cloned().ok_or_else(|| format!("there is no part {name:?}"))?;
            return self.package_part_at(hud, &part, at).map(PartTo::Hud);
        }
        let Front::Ours(screen) = front else {
            return Err("Only a screen of ours and a HUD of a package are made of the kit's parts".to_owned());
        };
        let size = parts::named(name).ok_or_else(|| format!("there is no part {name:?}"))?.size();
        let to = at.map_or_else(|| self.menus_room(front, size), |at| corner(size, at));
        self.ui_screens.edit.ours.doc(screen)?.with_part(name, to)?;
        Ok(PartTo::Page(to))
    }

    pub(crate) fn menus_use_part(&mut self, front: &Front, name: &str, at: Option<[f32; 2]>) -> Result<(), String> {
        let part = name.to_owned();
        match (self.menus_part_to(Some(front), name, at)?, front) {
            (PartTo::Hud(at), Front::Package(hud)) => return self.package_act(hud, PackageHudAction::AddPart { part, at }),
            (PartTo::Page(at), _) => self.dispatch(Action::UiEdit(EditAction::AddPart { part, at })),
            (PartTo::Hud(_), _) => {}
        }
        Ok(())
    }

    /// The part or the icon `piece` of `front` is of.
    pub fn menus_part(&mut self, front: &Front, piece: &Piece) -> Option<OnScreen> {
        let (Front::Ours(screen), Some(id)) = (front, piece.part.as_ref()) else { return None };
        let doc = self.ui_screens.edit.ours.doc(screen).ok()?;
        let of = doc.parts.get(id)?;
        let icon = of.icon.is_some();
        let name = of.part.clone().or_else(|| of.icon.clone())?;
        let words = if icon { icons::named(&name).map(|i| i.words.clone()) } else { parts::named(&name).map(|p| p.words.clone()) };
        Some(OnScreen { id: id.clone(), words: words.unwrap_or_else(|| name.clone()), name, icon, own: own_words(doc, id, &piece.id) })
    }

    /// The pieces of `front` that a part can be made of.
    pub fn menus_part_pieces(&mut self, front: &Front) -> Vec<Piece> {
        let (Front::Ours(screen), Some(pieces)) = (front, self.pieces(front)) else { return Vec::new() };
        let Ok(doc) = self.ui_screens.edit.ours.doc(screen) else { return Vec::new() };
        let goes = |p: &&Piece| parts::part_from(doc, std::slice::from_ref(&p.id), "part", "Part").is_ok();
        pieces.iter().filter(goes).cloned().collect()
    }

    /// The part `ids` of `front` would make, or what is wrong with it.
    pub fn menus_part_made(&mut self, front: &Front, ids: &[String], name: &str, words: &str) -> Result<Part, String> {
        let Front::Ours(screen) = front else {
            return Err("Only the pieces of a screen of ours make a part".to_owned());
        };
        self.ui_screens.edit.ours.part_of(screen, ids, name, words)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Pick;
    use crate::app::screen_kit::ui_kit::views::{OptionValue, Options};

    const PAGE: &str = "layout.list";

    /// A list at the left, so the right has room.
    fn page() -> (App, Front) {
        let mut app = App::new();
        app.ui_screens.edit.ours.set_checkout(None);
        let states = crate::app::UiScreens::tree().into_iter().find(|(n, _)| *n == PAGE).unwrap().1;
        app.dispatch(Action::UiPick(Pick::Native { screen: PAGE.into(), state: states[0].clone() }));
        let options: Options = [("place".to_owned(), OptionValue::Choice("left".to_owned()))].into_iter().collect();
        app.dispatch(Action::UiEdit(EditAction::SetView { view: "list".into(), options }));
        (app, Front::Ours(PAGE.into()))
    }

    fn of_part(app: &mut App, front: &Front) -> Vec<Piece> {
        app.pieces(front).unwrap().iter().filter(|p| p.part.is_some()).cloned().collect()
    }

    fn uses(app: &mut App) -> usize {
        app.ui_screens.edit.ours.doc(PAGE).unwrap().parts.len()
    }

    #[test]
    fn a_corner_is_round_the_pointer_and_stays_on_the_page() {
        assert_eq!(corner([100, 20], [320.0, 240.0]), [-50, 10]);
        let safe = layout::SAFE;
        assert_eq!(corner([100, 20], [0.0, 0.0]), [safe.left, safe.top]);
        assert_eq!(corner([100, 20], [640.0, 480.0]), [safe.right - 100, safe.bottom + 20]);
    }

    #[test]
    fn a_part_is_put_on_moved_worded_copied_and_taken_off_each_in_one_step() {
        let (mut app, front) = page();
        assert_eq!(uses(&mut app), 0);
        app.menus_use_part(&front, "fact", None).unwrap();
        assert_eq!(app.ui_screens.edit.last_error, None);
        let on = of_part(&mut app, &front);
        assert_eq!(on.len(), 2, "a label and its value: {on:?}");
        assert!(app.piece_picked(&front).is_some_and(|id| on.iter().any(|p| p.id == id)), "it is picked");
        assert!(on.iter().all(|p| p.stays.is_none() && p.keeps.is_some()));
        // One of its pieces moved moves both.
        let mut to = on[0].at;
        (to[1], to[3]) = (to[1] + 6.0, to[3] + 6.0);
        let put = app.piece_put(&front, &on[0], to, None, false).unwrap();
        app.dispatch(put);
        let moved = of_part(&mut app, &front);
        assert!(moved.iter().zip(&on).all(|(a, b)| a.at[1] == b.at[1] + 6.0), "{moved:?}");
        // Its words, and the part's own again.
        let own = app.menus_part(&front, &moved[0]).unwrap().own.unwrap();
        let type_over = |app: &mut App, text: &str| app.dispatch(Action::UiEdit(EditAction::SetText { id: moved[0].id.clone(), text: text.into() }));
        let texts = |app: &mut App| app.ui_screens.edit.ours.doc(PAGE).unwrap().parts[0].texts.len();
        type_over(&mut app, "Server");
        assert_eq!((texts(&mut app), of_part(&mut app, &front)[0].text.as_deref()), (1, Some("Server")));
        type_over(&mut app, &own);
        assert_eq!(texts(&mut app), 0);
        app.dispatch(Action::UiEdit(EditAction::Duplicate { id: moved[0].id.clone() }));
        assert_eq!(uses(&mut app), 2);
        app.dispatch(Action::UiEdit(EditAction::Hide { id: moved[0].id.clone() }));
        assert_eq!(uses(&mut app), 1);
        assert_eq!(app.ui_screens.edit.last_error, None);
        for _ in 0..6 {
            app.ui_screens.edit.ours.undo().unwrap();
        }
        assert_eq!(uses(&mut app), 0);
    }

    #[test]
    fn a_part_goes_on_no_screen_without_a_view_and_no_menu_of_the_game() {
        let (mut app, _) = page();
        assert!(app.menus_part_to(None, "fact", None).is_err());
        assert!(app.menus_part_to(Some(&Front::Menu("a".into())), "fact", None).unwrap_err().contains("screen of ours"));
        assert_eq!(PartTo::Hud(None).does(), "Adds it. The game says where it is");
        assert!(app.menus_part_to(Some(&Front::Ours("kit.example".into())), "fact", None).unwrap_err().contains("view"));
    }

    #[test]
    fn a_piece_its_view_places_stays_and_the_rows_make_no_part() {
        let (mut app, front) = page();
        app.menus_use_part(&front, "note", None).unwrap();
        let can = app.menus_part_pieces(&front);
        assert!(can.iter().any(|p| p.part.is_some()), "{can:?}");
        assert!(can.iter().all(|p| p.id != "title" && !p.id.starts_with("row.")));
        let ids: Vec<String> = can.iter().filter(|p| p.part.is_some()).map(|p| p.id.clone()).collect();
        assert_eq!(app.menus_part_made(&front, &ids, "again", "Again").unwrap().pieces.len(), 2);
        assert!(app.menus_part_made(&front, &[], "again", "Again").is_err());
        let all = app.pieces(&front).unwrap();
        assert!(all.iter().filter(|p| p.part.is_none()).any(|p| p.stays.is_some()));
    }
}
