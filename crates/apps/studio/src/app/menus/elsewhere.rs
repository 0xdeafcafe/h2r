//! What the checks find of what is in front where it is not looked at now:
//! in another language, for another number of players, in a window of another
//! size (docs/apps/studio/design/hud-ui.md, "Faults in red"). One such place
//! is looked at a frame, so a picker can mark it before anyone goes there.

use hud_edit::shapes::{self, Window};
use hud_edit::{HudState, Mode, checks};
use tags::localization::Language;
use tags::say::Say;

use super::{App, Size, mode_for};
use crate::app::pieces::{Check, Front, as_shipped, hud_piece, of_finding};

/// Another way to look at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    Say(Say),
    /// So many players on one screen.
    Players(u8),
    Size(Size),
}

impl Where {
    /// What it is called: "German", "2 players", "21:9".
    pub fn words(self) -> String {
        match self {
            Self::Say(say) => super::texts::say_name(say).to_owned(),
            Self::Players(1) => "1 player".to_owned(),
            Self::Players(n) => format!("{n} players"),
            Self::Size(size) => size.words().0.to_owned(),
        }
    }

    /// The same two for a screen: three players have the corner four have.
    fn same(self, other: Self) -> bool {
        match (self, other) {
            (Self::Players(a), Self::Players(b)) => mode_for(a) == mode_for(b),
            (a, b) => a == b,
        }
    }
}

/// What it was looked at with: the drawing, the words and the part of a split
/// screen.
type At = (u64, Say, Mode, bool);

#[derive(Debug, Default)]
pub struct Elsewhere {
    of: Option<(Front, At)>,
    left: Vec<Where>,
    found: Vec<(Where, Vec<Check>)>,
}

impl Elsewhere {
    /// Dropping the picture also drops its warnings. Another view can
    /// select a screen before its drawing is ready for checks.
    pub(crate) fn retain_for(&mut self, front: Option<&Front>) {
        if self.of.as_ref().is_some_and(|(of, _)| Some(of) != front) {
            *self = Self::default();
        }
    }

    /// The faults there, once it was looked at.
    pub fn at(&self, there: Where) -> &[Check] {
        self.found.iter().find(|(w, _)| w.same(there)).map_or(&[], |(_, all)| all)
    }

    /// Every place with a fault that `now` has not.
    pub fn others<'a>(&'a self, now: &'a [Check]) -> impl Iterator<Item = (Where, &'a Check)> {
        let new = move |check: &Check| !now.iter().any(|c| c.warning && c.same(check));
        self.found.iter().flat_map(move |(at, all)| all.iter().filter(move |c| new(c)).map(|c| (*at, c)))
    }

    /// Whether every place was looked at.
    pub fn done(&self) -> bool {
        self.of.is_some() && self.left.is_empty()
    }

    /// How many places are still to be looked at.
    pub fn left(&self) -> usize {
        self.left.len()
    }

    fn put(&mut self, there: Where, all: Vec<Check>) {
        let faults: Vec<Check> = all.into_iter().filter(|c| c.warning).collect();
        match self.found.iter_mut().find(|(w, _)| *w == there) {
            Some((_, found)) => *found = faults,
            None => self.found.push((there, faults)),
        }
    }

    /// Follows what is in front. An edit has every place looked at again,
    /// what was found staying until then. Other words or another player are
    /// no edit.
    fn follow(&mut self, front: &Front, at: At, places: impl FnOnce() -> Vec<Where>) {
        let edited = match &self.of {
            Some((of, was)) if of == front => {
                if was.0 == at.0 {
                    return;
                }
                (was.1, was.2) == (at.1, at.2)
            }
            _ => {
                self.found.clear();
                true
            }
        };
        self.of = Some((front.clone(), at));
        if edited {
            self.left = places();
            self.left.reverse();
        }
    }
}

/// The windows a HUD may be in that the checks at 4:3 do not see.
const SIZES: [Size; 4] = [Size::Hd, Size::Wide, Size::Phone, Size::Browser];

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Every other way `front` is looked at.
    fn menus_places(&mut self, front: &Front) -> Vec<Where> {
        let mut out = Vec::new();
        let words = [Say::Longest, Say::Stretched].map(Where::Say);
        match front {
            Front::Ours(_) => out.push(words[1]),
            Front::Menu(_) | Front::Hud(_) => {
                for language in Language::ALL {
                    if self.ui_screens.coverage(language).is_none_or(|c| c.texts > 0) {
                        out.push(Where::Say(Say::In(language)));
                    }
                }
                out.extend(words);
            }
            _ => {}
        }
        if front.is_hud() {
            let modes = crate::app::shapes::modes_of(front);
            out.extend([1, 2, 4].into_iter().filter(|n| modes.contains(&mode_for(*n))).map(Where::Players));
            out.extend(SIZES.map(Where::Size));
        }
        out
    }

    /// Looks at `front` in one more place. Whether there are more.
    pub fn menus_look(&mut self, front: &Front) -> bool {
        let Some(rev) = self.flat_rev(front) else { return false };
        let at = (rev, self.menus.said(), self.flat_mode(front), self.shapes.centred);
        let places = if self.menus.elsewhere.of.as_ref().is_some_and(|(of, was)| of == front && was.0 == rev) { Vec::new() } else { self.menus_places(front) };
        self.menus.elsewhere.follow(front, at, || places);
        let Some(there) = self.menus.elsewhere.left.last().copied() else { return false };
        // One whose bytes are on their way is looked at again.
        if let Some(found) = self.menus_checks_at(front, there) {
            self.menus.elsewhere.left.pop();
            self.menus.elsewhere.put(there, found);
        }
        true
    }

    fn menus_checks_at(&mut self, front: &Front, there: Where) -> Option<Vec<Check>> {
        let (say, mode) = (self.menus.said(), self.flat_mode(front));
        match there {
            Where::Say(say) if front.is_menu() => self.ui_screens.checks_in(say),
            Where::Say(say) => self.hud_checks_at(mode, say),
            Where::Players(n) => match front {
                Front::Package(name) => Some(self.package_checks_in(name, mode_for(n)).unwrap_or_default()),
                _ => self.hud_checks_at(mode_for(n), say),
            },
            Where::Size(size) => Some(self.menus_meets(front, self.menus.window_of(size))),
        }
    }

    fn hud_checks_at(&mut self, mode: Mode, say: Say) -> Option<Vec<Check>> {
        let shown = self.menus.said();
        let state = HudState { mode, ..self.hud.state.clone() };
        let read = self.hud.read("a HUD looked at another way", |session| {
            let nothing = || "It has nothing to draw".to_owned();
            let _ = session.set_say(say);
            let now = session.draw(&state).ok_or_else(nothing);
            let was = session.draw_before(&state).ok_or_else(nothing);
            let _ = session.set_say(shown);
            let of = |p: hud_edit::render::Picture| checks::check(&p).iter().map(|f| of_finding(f, &hud_piece)).collect::<Vec<_>>();
            Ok(as_shipped(of(now?), &of(was?)))
        });
        match read {
            Ok(found) => Some(found),
            Err(_) if self.hud.reading() => None,
            Err(_) => Some(Vec::new()),
        }
    }

    /// What of `front` meets in `window` that does not at 4:3. A menu stays
    /// as it is in the middle of any.
    pub(crate) fn menus_meets(&mut self, front: &Front, window: Window) -> Vec<Check> {
        let (mode, pinned) = (self.flat_mode(front), !self.shapes.centred);
        let by = |p: &hud_edit::render::Placed| [shapes::shift(window, mode, p.held, pinned), 0];
        match front {
            Front::Hud(_) => {
                let of = |p: &hud_edit::render::Picture| checks::meets(p, &by).iter().map(|f| of_finding(f, &hud_piece)).collect::<Vec<_>>();
                let now = self.hud.shot().map(|s| of(&s.picture)).unwrap_or_default();
                let was = self.hud.before().map(|s| of(&s.picture)).unwrap_or_default();
                as_shipped(now, &was)
            }
            Front::Package(_) => self.package_seen(|picture| checks::meets(picture, &by)),
            _ => Vec::new(),
        }
    }

    /// Goes to look at it there.
    pub(crate) fn menus_go_to(&mut self, there: Where) {
        use super::MenusAction as Act;
        let act = match there {
            Where::Say(say) => Act::Say(say),
            Where::Players(n) => Act::Players(n),
            Where::Size(size) => Act::Size(size),
        };
        self.run_menus(act);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(kind: &str, warning: bool) -> Check {
        Check { warning, kind: kind.into(), ..Check::default() }
    }

    const GERMAN: Where = Where::Say(Say::In(Language::German));

    #[test]
    fn an_edit_has_every_place_looked_at_again_and_other_words_do_not() {
        let mut e = Elsewhere::default();
        let front = Front::Ours("kit.choices".into());
        let at = |rev, say| (rev, say, Mode::Full, false);
        let places = || vec![GERMAN, Where::Say(Say::Stretched)];
        e.follow(&front, at(1, Say::default()), places);
        assert_eq!(e.left.last(), Some(&GERMAN), "in order");
        e.left.clear();
        e.put(GERMAN, vec![check("cut_off", true), check("wide", false)]);
        assert_eq!(e.at(GERMAN).len(), 1, "a note is no fault");
        e.follow(&front, at(2, Say::Stretched), places);
        assert!(e.done(), "only the words are others");
        e.follow(&front, at(3, Say::Stretched), places);
        assert!(!e.done() && e.at(GERMAN).len() == 1, "what was found stays until it is looked at again");
        e.follow(&Front::Ours("skulls".into()), at(3, Say::Stretched), places);
        assert!(e.at(GERMAN).is_empty());
    }

    #[test]
    fn what_is_seen_now_is_not_told_of_elsewhere() {
        let mut e = Elsewhere::default();
        e.put(GERMAN, vec![check("cut_off", true), check("text_overlap", true)]);
        let now = [check("cut_off", true), check("text_overlap", false)];
        assert_eq!(e.others(&now).map(|(at, c)| (at, c.kind.as_str())).collect::<Vec<_>>(), [(GERMAN, "text_overlap")]);
    }

    #[test]
    fn three_players_have_the_corner_four_have() {
        let mut e = Elsewhere::default();
        e.put(Where::Players(4), vec![check("off_screen", true)]);
        assert_eq!(e.at(Where::Players(3)).len(), 1);
        assert!(e.at(Where::Players(2)).is_empty());
        assert_eq!((Where::Players(1).words(), Where::Size(Size::Wide).words()), ("1 player".into(), "21:9".into()));
    }

    #[test]
    fn a_screen_of_ours_is_looked_at_in_drawn_out_words() {
        let mut app = App::new();
        app.ui_screens.edit.ours.set_checkout(None);
        let front = Front::Ours("kit.choices".into());
        app.run_menus(super::super::MenusAction::Pick(front.clone()));
        while app.menus_look(&front) {}
        assert!(app.menus.elsewhere.done());
        assert_eq!(app.menus.elsewhere.found.len(), 1);
    }
}
