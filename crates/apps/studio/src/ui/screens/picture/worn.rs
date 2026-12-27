//! Every model and every surface of the level that wears the picture, under
//! the one it is painted on (docs/apps/studio/design/picture.md, "Wrap").

use map::FourCC;

use crate::app::bitmap_preview::{Subject, User};
use crate::ui::kit::field::search;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::row::{Row, group};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::size;
use crate::ui::kit::touch::scroll;
use crate::ui::screens::parts::{leaf, open_tag, words_in};
use crate::ui::shell::Cx;
use crate::ui::tags::class;

/// The rows it shows without a scroll. One with more has a search.
const ROWS: usize = 7;

#[derive(Default)]
pub(super) struct Worn {
    typed: String,
}

/// How many of them are models.
fn models(users: &[User]) -> usize {
    users.iter().filter(|u| u.surface.is_none()).count()
}

fn heads(users: &[User]) -> usize {
    let models = models(users);
    usize::from(models > 0) + usize::from(models < users.len())
}

impl Worn {
    /// How high it is.
    pub(super) fn height(users: &[User]) -> f32 {
        let find = if users.len() > ROWS { size::SEARCH } else { 0.0 };
        (users.len() + heads(users)).clamp(1, ROWS) as f32 * size::ROW + find
    }

    /// The list. `now` is what is shown; the one that was picked.
    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, room: [f32; 2], users: &[User], now: &Subject) -> Option<Subject> {
        let (ui, focused) = (cx.ui, cx.focused);
        if users.is_empty() {
            words_in(ui, "Nothing in this level wears it");
            return None;
        }
        let mut left = room[1];
        if users.len() > ROWS {
            let tip = Tip::new("Find", "Shows only what has these words");
            search(ui, "picture-worn-find", tip, "Find what wears it", &mut self.typed, room[0]);
            left -= size::SEARCH;
        } else {
            self.typed.clear();
        }
        let typed = self.typed.to_lowercase();
        let found = |u: &&User| typed.split_whitespace().all(|w| u.key().to_lowercase().contains(w));
        let (mut to, mut opens) = (None, None);
        scroll(ui, "##picture-worn", [room[0], left.max(size::ROW)], || {
            if !users.iter().any(|u| found(&u)) {
                group(ui, "Nothing by that name");
            }
            for (name, level) in [("Models", false), ("The level", true)] {
                let rows: Vec<&User> = users.iter().filter(|u| u.surface.is_some() == level).filter(found).collect();
                if rows.is_empty() {
                    continue;
                }
                group(ui, &format!("{name}   {}", rows.len()));
                for user in rows {
                    let (key, subject) = (user.key(), Subject::User(user.key()));
                    let note = if level { leaf(&user.name) } else if user.in_scenario { "Placed" } else { "" };
                    let icon = if level { Icon::Face } else { class::icon(user.group) };
                    let (what, does) = if level { ("Open its material", "Opens the material that puts the picture there") } else { ("Open it", "Opens it in a tab") };
                    let row = Row::new(&key, user.label()).list().icon(icon).note(note).does(&key).selected(subject == *now, focused);
                    let hit = row.trail_on_hover(Icon::Open, what, does).show(ui);
                    if hit.clicked {
                        to = Some(subject);
                    }
                    if hit.trail || hit.opened {
                        opens = Some(user);
                    }
                }
            }
        });
        if let Some(user) = opens {
            let shader = user.shaders.first().filter(|_| user.surface.is_some());
            let (class, path) = shader.map_or((user.group, &user.name), |s| (FourCC(*b"shad"), s));
            open_tag(cx.app, class, path, cx.actions);
        }
        to
    }
}
