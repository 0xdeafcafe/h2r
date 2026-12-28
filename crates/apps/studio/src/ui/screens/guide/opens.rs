//! What a try of the picked thing opens, what is done there and what it
//! needs, with the package Practice under it.

use super::{Guide, attempt, tries};
use crate::app::guide::Topic;
use crate::ui::guide::{icon, show};
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::form::band;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Column, Pad};
use crate::ui::kit::prose;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::screens::parts::buttons;
use crate::ui::shell::Cx;
#[cfg(feature = "native")]
use crate::{app::Action, app::practice::PracticeAct};

const INSET: f32 = space::LEVEL_CARD_INSET;

impl Guide {
    pub(super) fn opens(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let topic = self.topic();
        let off = cx.app.try_off(topic);
        let mut hit = None;
        Area::here(ui, cx.room).scroll(ui, "##guide-opens", |body| {
            body.inset(Pad::all(space::EDGE), |head| {
                super::illustration::topic(cx, head, topic);
                head.put(|w| prose::say(ui, t::TEXT, topic.lead, w));
            });

            let [done, opens, needs, practice] = &mut self.open;
            details(ui, body, topic, off.as_deref(), done, opens, needs);
            body.inset(Pad::all(INSET), |foot| {
                let does = tries(topic);
                let actions = [
                    Button::new("guide-read", "Read the page", "Opens its page of the guide").key(Bound::Own("Space")),
                    Button::new("guide-try", "Try it", &does).key(Bound::Own("Enter")).tone(Tone::Primary).off(off.as_deref()),
                ];
                hit = buttons(ui, foot, &actions);
            });
            practised(cx, body, practice);
        });
        match hit {
            Some(0) => show(cx.app, topic.page),
            Some(_) => attempt(cx, topic),
            None => {}
        }
    }
}

fn details(ui: &dear_imgui_rs::Ui, body: &mut Column<'_>, topic: &Topic, off: Option<&str>, done: &mut bool, opens: &mut bool, needs: &mut bool) {
    let list_pad = Pad { top: space::ICON, bottom: space::ICON, ..Pad::sides(INSET, 0.0) };
    body.put(|_| band(ui, "guide-does", "What you will do", "", done));
    if *done {
        body.inset(Pad { top: space::WORD, ..list_pad }, |list| {
            list.gap(space::ICON);
            for (n, said) in topic.steps.iter().enumerate() {
                list.put(|w| prose::step(ui, n, "", said, w));
            }
        });
    }
    body.put(|_| band(ui, "guide-opens", "It opens", "", opens));
    if *opens {
        body.inset(list_pad, |list| {
            list.gap(space::ICON);
            for o in topic.opens {
                list.put(|w| prose::thing(ui, icon(o.like), o.name, o.note, w));
            }
        });
    }
    body.put(|_| band(ui, "guide-needs", "Needs", "", needs));
    if *needs {
        body.inset(list_pad, |list| {
            list.gap(space::ICON);
            if let Some(why) = off {
                list.put(|w| prose::thing(ui, Icon::Warning, why, "", w));
            } else if !topic.level.is_empty() {
                list.put(|w| prose::thing(ui, Icon::Done, "Your Halo 2 disc", "", w));
            }
            if !topic.needs.is_empty() {
                list.put(|w| prose::thing(ui, Icon::Info, topic.needs, "", w));
            }
        });
    }
}

/// The package a try is kept in, and what can be done with it.
#[cfg(feature = "native")]
fn practised(cx: &mut Cx<'_, '_>, body: &mut Column<'_>, open: &mut bool) {
    use crate::app::frame::plural;
    use crate::app::patch_store::package_label;

    let ui = cx.ui;
    let now = cx.app.practice();
    let things = now.things.map_or_else(String::new, |n| plural(n, "thing", "things"));
    body.put(|_| band(ui, "guide-practice", "Practice", &things, open));
    if !*open {
        return;
    }
    let pad = Pad { top: space::WORD, bottom: INSET, ..Pad::sides(INSET, 0.0) };
    body.inset(pad, |inner| {
        let said = match (now.things, now.saves) {
            (None, _) => "Everything you try is kept in one package, *Practice*, which is made at your first try. Your own packages are not touched.",
            (Some(_), true) => "What you save goes to *Practice* now. Your own packages are not touched.",
            (Some(_), false) => "Everything you try is kept in this one package. Begin it again whenever you like.",
        };
        inner.put(|w| prose::say(ui, t::LABEL, said, w));
        if now.things.is_none() {
            return;
        }
        inner.space(space::WORD);
        let before = cx.app.practice_before();
        let back = before.as_deref().map_or_else(|| "Stop saving to it".to_owned(), |id| format!("Save to {} again", package_label(id)));
        let unsaved = (cx.app.unsaved_count() > 0).then_some("Save what you changed first, or let it go");
        let mut all = vec![
            (PracticeAct::Again, Button::new("guide-practice-again", "Start it again", "An empty Practice in its place. The status bar puts this one back").off(unsaved)),
            (PracticeAct::Throw, Button::new("guide-practice-throw", "Throw it away", "Takes the package away. The status bar puts it back").off(unsaved)),
        ];
        if now.saves {
            all.insert(0, (PracticeAct::Leave, Button::new("guide-practice-leave", &back, "What you save goes where it went before. Practice stays").off(unsaved)));
        }
        let actions: Vec<Button<'_>> = all.iter().map(|(_, b)| *b).collect();
        if let Some(n) = buttons(ui, inner, &actions) {
            cx.actions.push(Action::Practice(all[n].0));
        }
    });
}

/// The page has no Practice: what is saved goes in the package of the level.
#[cfg(not(feature = "native"))]
fn practised(cx: &mut Cx<'_, '_>, body: &mut Column<'_>, open: &mut bool) {
    let ui = cx.ui;
    body.put(|_| band(ui, "guide-practice", "Keeping it", "", open));
    if !*open {
        return;
    }
    let pad = Pad { top: space::WORD, bottom: INSET, ..Pad::sides(INSET, 0.0) };
    body.inset(pad, |inner| {
        let said = "Your disc is not changed. `Ctrl+S` or `Cmd+S` keeps what you did in a package in this browser, and it is there again when the level opens. *File > Save patched copy* downloads the level with it in.";
        inner.put(|w| prose::say(ui, t::LABEL, said, w));
    });
}

impl Guide {
    /// The two bands of Getting started, then the cards to read or try.
    pub(super) fn outline(&mut self, cx: &mut Cx<'_, '_>) {
        use crate::app::guide::TOPICS;
        use crate::ui::kit::row::Row;

        let ui = cx.ui;
        Area::here(ui, cx.room).scroll(ui, "##guide-outline", |body| {
            for (n, section) in ["First steps", "What do you want to make?"].iter().enumerate() {
                let key = format!("guide-section-{n}");
                if body.put(|_| Row::new(&key, section).icon(Icon::List).does("Scroll to this section").show(ui)).clicked {
                    self.jump = Some(n);
                }
            }
            for (n, topic) in TOPICS.iter().enumerate() {
                let key = format!("guide-outline-{}", topic.id);
                if body.put(|_| Row::new(&key, topic.name).tree(1, None).icon(icon(topic.page)).selected(n == self.picked, cx.focused).does(topic.lead).show(ui)).clicked {
                    self.picked = n;
                    self.jump = Some(2 + n);
                    cx.show_pane(super::OPENS);
                }
            }
        });
    }
}
