//! What uses a limit (docs/apps/studio/globals-editor.md, "Limits"): the
//! kinds of thing the row picked in Limits counts, the most of a kind first.
//! It is there while Limits is open on a row that counts what is placed.

use std::collections::BTreeSet;

use game_values::limits::{Near, thousands};

use crate::app::frame::Drawer;
use crate::app::shell::Page;
use crate::app::{Action, App};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::row::Row;
use crate::ui::kit::tokens::size;
use crate::ui::screens::world::level::kind_named;
use crate::ui::shell::{Cx, Pane, Place, SharedPane};

/// The kinds listed before all of them are asked for.
const FIRST: usize = 9;

#[derive(Default)]
pub(super) struct LimitUses {
    /// The row its folds are of.
    shown: Option<&'static str>,
    shut: bool,
    all: bool,
    /// The kinds that list their placements.
    open: BTreeSet<String>,
}

fn row(app: &App) -> Option<&'static str> {
    (app.frame.drawer == Some(Drawer::Limits)).then_some(app.limits.picked).flatten()
}

impl SharedPane for LimitUses {
    fn pane(&self) -> Pane {
        Pane::new("limit-uses", "What uses it", Icon::List, Place::Below).size(size::FORM_W)
    }

    fn beside(&self, app: &App, page: Page) -> bool {
        page == Page::World && row(app).is_some_and(|id| app.limit_places(id).is_some())
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let Some(count) = cx.app.picked_limit() else { return };
        if self.shown != Some(count.limit.id) {
            (self.shown, self.all) = (Some(count.limit.id), false);
            self.open.clear();
        }
        let now = count.now.unwrap_or(0);
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        pane.top(size::PANE_TOOLS, |head| {
            let over = now.saturating_sub(count.limit.xbox);
            let words = format!("Pick the last {}", thousands(over.max(1)));
            let off = (count.near() != Near::Over).then_some("It is not over what an original Xbox keeps");
            let last = Button::new("limit-last", &words, "Selects the last placed, which are the ones too many").off(off);
            bar::pane_tools(ui, head.width(), last.natural(ui), |end| match end {
                End::Left => bar::said(ui, &format!("Keep {} or fewer", thousands(count.limit.xbox))),
                End::Right => {
                    if bar::centred(ui, size::button(), || last.show(ui))
                        && let Err(why) = cx.app.pick_last(usize::try_from(over).unwrap_or(usize::MAX))
                    {
                        cx.app.error(why);
                    }
                }
            });
        });
        let users = cx.app.limit_users(count.limit.what);
        pane.fill(|room| {
            room.scroll(ui, "##limit-uses", |_| {
                let Some(block) = users.first().map(|u| u.block).or_else(|| cx.app.limit_places(count.limit.id)) else { return };
                let (icon, name) = kind_named(block);
                let hit = Row::new("limit-uses-all", name).tree(0, Some(!self.shut)).icon(icon).note(&thousands(now)).does("Selects all of them").show(ui);
                if let Some(open) = hit.fold {
                    self.shut = !open;
                } else if hit.clicked
                    && let Err(why) = cx.app.pick_limit(Some(count.limit.id))
                {
                    cx.app.error(why);
                }
                if self.shut {
                    return;
                }
                let some = if self.all { users.len() } else { users.len().min(FIRST) };
                for user in &users[..some] {
                    let open = self.open.contains(&user.name);
                    let hit = Row::new(&format!("limit-use-{}", user.name), &user.name)
                        .tree(1, Some(open))
                        .icon(icon)
                        .note(&thousands(user.at.len() as u64))
                        .does("Selects these in the level")
                        .show(ui);
                    match hit.fold {
                        Some(true) => _ = self.open.insert(user.name.clone()),
                        Some(false) => _ = self.open.remove(&user.name),
                        None if hit.clicked => cx.actions.push(Action::SelectMany(user.at.iter().rev().map(|&i| (block, i)).collect())),
                        None => {}
                    }
                    for &i in user.at.iter().filter(|_| open) {
                        let on = cx.app.session.selected() == Some((block, i));
                        let hit = Row::new(&format!("limit-use-{}-{i}", user.name), &format!("#{i}"))
                            .tree(2, None)
                            .selected(on, cx.focused)
                            .does("Selects this one. Twice goes to it")
                            .show(ui);
                        if hit.opened {
                            cx.actions.push(Action::Select(Some((block, i))));
                            cx.actions.push(Action::FocusSelected);
                        } else if hit.clicked {
                            cx.actions.push(Action::Select(Some((block, i))));
                        }
                    }
                }
                if users.len() > some {
                    let words = format!("Show all {} kinds", users.len());
                    self.all = Button::new("limit-uses-more", &words, "Lists every kind").tone(Tone::Link).show(ui);
                }
            });
        });
    }
}
