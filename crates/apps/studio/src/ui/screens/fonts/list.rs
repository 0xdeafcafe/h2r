//! The fonts there are, each with a line drawn in it. The lines are made
//! one a frame, so that a disc's fonts never hold the window up.

use std::collections::BTreeMap;
use std::sync::Arc;

use dear_imgui_rs::{Key, StyleVar};

use super::{bare, is_open};
use crate::app::Action;
use crate::app::font_edit::{self, Listed, Origin};
use crate::app::map_pack::Picture;
use crate::ui::kit::feedback::Level;
use crate::ui::kit::tile::Strip;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::parts::{fact, says, words_in};
use crate::ui::shell::Cx;

const KEY: &str = "fonts/line-in-";
/// What each font is shown by, where it has the letters.
const WORDS: &str = "The quick brown fox 0123456789";
/// With fewer of its letters than this a font is of signs, and shows the
/// first of its own.
const LETTERS: usize = 8;
const SIGNS: usize = 24;

type Drawn = Result<Arc<Picture>, String>;

#[derive(Default)]
pub(super) struct List {
    /// The source the lines are of.
    of: Option<Origin>,
    drawn: BTreeMap<String, Drawn>,
    /// The open font's own, and the edit it is of.
    open: Option<((String, u64), Drawn)>,
    /// The one last brought into sight.
    seen: Option<String>,
}

/// The font the page starts on: the one the game calls first.
pub(super) fn front(list: &[Listed]) -> Option<&str> {
    let named = list.iter().filter_map(|f| f.slots.first().map(|slot| (slot, f))).min_by_key(|(slot, _)| **slot);
    named.map(|(_, f)| f).or(list.first()).map(|f| f.name.as_str())
}

/// The line a font of the characters `own` is shown by.
fn shown_by(own: &[u16]) -> String {
    let has = |c: &char| u16::try_from(u32::from(*c)).is_ok_and(|u| own.binary_search(&u).is_ok());
    let words: String = WORDS.chars().filter(has).collect();
    if words.chars().filter(|c| !c.is_whitespace()).count() >= LETTERS {
        return words;
    }
    own.iter().filter(|u| **u > 0x20).take(SIGNS).filter_map(|u| char::from_u32(u32::from(*u))).collect()
}

fn draw_in(font: &font::Font<'_>) -> Drawn {
    let own: Vec<u16> = font_edit::rows(font).iter().map(|r| r.unit).collect();
    font_edit::line_in(font, &shown_by(&own)).map(Arc::new)
}

fn read_and_draw(origin: &Origin, name: &str) -> Drawn {
    let bytes = font_edit::read(origin, name)?;
    let font = font::Font::parse(&bytes).map_err(|e| e.to_string())?;
    draw_in(&font)
}

/// How the game calls a font: its places in the table.
fn called(slots: &[usize]) -> String {
    match slots {
        [] => String::new(),
        [one] => format!("font {one}"),
        all => format!("fonts {}", all.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")),
    }
}

fn does(f: &Listed) -> String {
    let game = if f.slots.is_empty() { "The game's table has no line for it" } else { "The game knows it by its lines in font_table.txt, from 0" };
    format!("Opens it. {} KB. {game}", f.bytes.div_ceil(1024))
}

impl List {
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let fe = &cx.app.font_edit;
        if self.of != fe.origin {
            // Before anything of this frame is drawn with them.
            cx.studio.map_list.forget(cx.gpu, KEY);
            *self = Self { of: fe.origin.clone(), ..Self::default() };
        }
        let Some(origin) = &fe.origin else {
            words_in(ui, "No disc or level is open");
            return;
        };
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
        let top = ui.cursor_screen_pos()[1];
        let path = origin.path();
        let short = path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
        fact(ui, "fonts-from", "From", &path.display().to_string(), &short);
        let list = match &fe.list {
            Ok(list) => list,
            Err(why) => return says(ui, Level::Error, why),
        };
        let open = fe.open.as_ref();
        if let Some(open) = open
            && open.origin != *origin
        {
            says(ui, Level::Info, &format!("{} is open from {}", open.name, open.origin.path().display()));
        }
        // The next line that is not drawn yet, and the open font's as it is.
        if let Some(f) = list.iter().find(|f| !self.drawn.contains_key(&f.name)) {
            self.drawn.insert(f.name.clone(), read_and_draw(origin, &f.name));
            crate::perf::keep_drawing("fonts' lines");
        }
        if let Some(open) = open {
            let key = (open.name.clone(), open.rev);
            if self.open.as_ref().is_none_or(|(was, _)| *was != key) {
                self.open = Some((key, draw_in(&open.font())));
            }
        }
        let at = list.iter().position(|f| is_open(open.map(|o| (o.name.as_str(), &o.origin)), Some(origin), &f.name));
        let mut to = None;
        if bare(ui, cx.focused) && !list.is_empty() {
            for (key, by) in [(Key::UpArrow, -1), (Key::DownArrow, 1)] {
                if ui.is_key_pressed(key) {
                    to = super::sheet::beside(at, by, list.len()).filter(|n| Some(*n) != at);
                }
            }
        }
        let left = (room[1] - (ui.cursor_screen_pos()[1] - top)).max(size::ROW);
        scroll(ui, "##fonts-list", [room[0], left], || {
            for (n, f) in list.iter().enumerate() {
                let on = at == Some(n);
                let drawn = match &self.open {
                    Some((_, drawn)) if on => Some(drawn),
                    _ => self.drawn.get(&f.name),
                };
                let picture = drawn.and_then(|d| d.as_ref().ok()).and_then(|p| Some((cx.studio.map_list.picture(cx.gpu, &format!("{KEY}{}", f.name), p)?, [p.width, p.height])));
                let nothing = match drawn {
                    None => "Reading\u{2026}",
                    Some(Err(why)) => why.as_str(),
                    Some(Ok(_)) => "It draws nothing",
                };
                let (id, note, does) = (format!("font-row-{}", f.name), called(&f.slots), does(f));
                let tip = Tip::new(&f.name, &does).key(Bound::Focused("Return"));
                let hit = Strip { id: &id, tip, note: &note, picture, nothing, selected: [on, cx.focused] }.show(ui);
                if hit.clicked && !on {
                    to = Some(n);
                }
                if on && self.seen.as_ref() != Some(&f.name) {
                    self.seen = Some(f.name.clone());
                    let (y, from) = (ui.window_pos()[1], ui.scroll_y());
                    if hit.min[1] < y || hit.max[1] > y + left {
                        ui.set_scroll_y((from + hit.min[1] - y - (left - (hit.max[1] - hit.min[1])) * 0.5).max(0.0));
                    }
                }
            }
        });
        cx.actions.extend(to.map(|n| Action::OpenFont(list[n].name.clone())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(name: &str, slots: &[usize]) -> Listed {
        Listed { name: name.into(), bytes: 2_000, slots: slots.to_vec() }
    }

    #[test]
    fn the_page_starts_on_the_font_the_game_calls_first() {
        let list = [listed("a-spare", &[]), listed("small", &[2, 4]), listed("title", &[1])];
        assert_eq!(front(&list), Some("title"));
        assert_eq!(front(&list[..1]), Some("a-spare"), "a folder with no table");
        assert_eq!(front(&[]), None);
    }

    #[test]
    fn a_font_is_shown_by_letters_it_has() {
        let letters: Vec<u16> = (0x20..0x7f).collect();
        assert_eq!(shown_by(&letters), WORDS);
        let capitals: Vec<u16> = std::iter::once(0x20).chain(0x41..0x5b).collect();
        assert_eq!(shown_by(&capitals), "ABCDEFGHIJKLMNOPQRSTUVWX", "too few of the line's");
        assert_eq!(shown_by(&[0x20, 0xe100, 0xe101]), "\u{e100}\u{e101}");
        assert_eq!(shown_by(&[]), "");
    }

    #[test]
    fn a_font_says_which_the_game_knows_it_by() {
        assert_eq!([called(&[]), called(&[2]), called(&[2, 5])], ["", "font 2", "fonts 2, 5"]);
        assert!(does(&listed("x", &[])).contains("no line") && does(&listed("x", &[1])).contains("2 KB"));
    }
}
